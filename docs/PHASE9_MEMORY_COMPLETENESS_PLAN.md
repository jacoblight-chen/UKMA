# UKMA Phase 9 — 記憶管理系統完備化實作計畫

**計畫版本：** `plan-9.0`
**日期：** 2026-12-02
**目標規格版本：** `1.3.0`（自 `1.2.3` **additive-only** 升級；`api_major` 維持 `1`）
**程式碼基線：** commit `92a2617ebad35b67920ac40384aa1e3045ce2d06`（2026-10-27）＋ 工作區未提交草稿（見 §1.3）
**權威來源：** [`docs/UKMA_v1.2.3_Full_Spec.md`](./UKMA_v1.2.3_Full_Spec.md)（§3 / §6 / §10 / §21–§29 / §31–§41）
**機器可讀追蹤檔：** [`docs/memory-completeness/plan.yaml`](./memory-completeness/plan.yaml)
**狀態來源（衍生理論）：** [`docs/implementation-status.yaml`](./implementation-status.yaml) → 新增 `phase9:` 區塊

---

## 0. 文件治理

### 0.1 效力

- 本計畫**不定義**新的 API 語意；任何 wire 級變更必須先取得一顆 ACCEPTED ADR（§4），再更新 `contracts/api/*` 與程式碼生成物。ADR 未 ACCEPTED 前，對應切片狀態必須為 `blocked: await-adr`。
- 本計畫不宣稱任何未實際執行過的 gate。`status: done` 的必要條件是**證據路徑存在且可在本機重跑**（§9）。
- 本計畫**取代** [`docs/IMPLEMENTATION_PLAN.md`](./IMPLEMENTATION_PLAN.md) 的範圍與排程；後者保留為歷史草稿。差異見 §0.4。

### 0.2 不變式（不得因本計畫而破壞）

1. `ukma-types` / `ukma-contracts` 不得依賴 domain crate 或 vendor SDK。
2. `code/document/memory/traceability` 只能經 Shared Core Ports 存取跨域資料。
3. vendor SDK 僅存在於 `crates/adapters/*`。
4. 37（→43）個封閉 error code、24（→26）個 scope、35（→43）個 event；新增一律走 registry + ADR。
5. 領域知識（code / document / accepted TraceLink）**不受** memory TTL / folding / eviction 影響。
6. 未配置的後端必須回 `UNAVAILABLE_ADAPTER` / `CAPABILITY_UNAVAILABLE`，不得靜默降級。
7. 單一 Writer Owner（`(tenant, project, domain, entity_id)`）、`etag` CAS、冪等鍵、outbox 語意保留。
8. 記憶管理系統不得讓記憶系統成為 code/document 的權威。

### 0.3 角色與職責

| 角色 | 職責 |
|---|---|
| Spec Owner | 核准 §4 的 ADR 與 §5 的 registry 擴充 |
| Slice Owner | 對單一 `M9-Sxx` 的交付物、測試、ledger 完整性負責 |
| Gate Runner | 在乾淨 checkout 執行 §8 命令，將輸出寫入 `docs/memory-completeness/evidence/` |
| Reviewer | 對 ledger 的 `changes` / `tests` / `license` 做獨立複核 |

### 0.4 與舊計畫的差異（修正）

| 舊計畫敘述 | 實際狀態 | 本計畫處理 |
|---|---|---|
| 「EmbeddingPort 未實作」 | 已實作：`static`、ONNX 真實推論、`openai_provider.rs`（草稿）、`vector_space.rs`（草稿） | 併入 `M9-S02` 的「接線與持久化」，不重做 |
| 「LLM 抽取完全缺失」 | `intelligence-core` 已有 9 個模組（LLM provider / ReAct / merge / session hook），但**無任何 crate 依賴它**且依賴方向倒置 | `M9-S04` 以「搬移 + 接線 + 分層修正」處理 |
| 「25 個 MAPI 操作」 | registry 現為 28 個 memory 操作 | 以現行 registry 為基準 |
| 未提及持久化接線 | `MemoryPersistence` 已寫好但僅測試使用；`Services::in_memory()` 為唯一 runtime wiring | 列為 `M9-S01`（P0 阻斷項） |

---

## 1. 現況基線（可機器驗證）

### 1.1 規模

| 項目 | 值 | 驗證 |
|---|---|---|
| Workspace crates | 30 | `Cargo.toml` members |
| Rust 行數（crates） | ≈ 99.8k | `*.rs` 行數統計 |
| 註冊操作 | 125（code 33 / document 17 / memory 28 / traceability 13 / system 5 / pro 29） | `contracts/api/operation-registry.yaml` |
| Schema | 166 | `implementation-status.yaml` |
| Contract checks | 9404 / 0 failed | `cargo run -p ukma-contract-check` |

### 1.2 已具備（不需重做）

- Fractal Memory 本體：WM/EM/SM/PM、FSRS、TTL、三級 folding、RL eviction、paging、reconsolidation、trust（Beta + Kalman）、poisoning quarantine、九階段 consolidation、procedure 生命週期、多語言 gate。
- 契約優先骨架：registry → codegen → `ukma-contract-check` → 5 類測試矩陣 → claim level 推導。
- Storage Ports + 6 adapters（filesystem / embedded / sqlite / postgres / qdrant / neo4j）、`SchemaVersionPort` + fail-closed migration runner。
- Code Intelligence：38 語言、16 parity + 29 pro 操作。
- Document Intelligence：MD / PDF（文字層）/ DOCX、source revision、關係。
- 5 surfaces：MCP / CLI / HTTP / VS Code / GitHub Action / LSP。

### 1.3 阻斷性現況（本計畫的直接輸入）

| ID | 事實 | 證據 |
|---|---|---|
| B-01 | 所有 surface 以 `Services::in_memory()` 建構；`MemoryService::new()` 為純 `BTreeMap`，重啟即失 | `crates/ukma-mcp/src/handlers.rs:252` |
| B-02 | `MemoryPersistence` / `with_persistence` / `flush` / `restore` 只存在於程式與測試，runtime 未接 | `crates/memory-domain/src/persistence.rs:25`、`service.rs:374` |
| B-03 | `memory.search` 每次查詢重濾整份語料、重建 `Bm25Index`，有 embedder 時**重算全語料 embedding** | `crates/memory-domain/src/search.rs:325` |
| B-04 | `VectorSpaceManager`（per-kind HNSW）、`retrieval_engine::pipeline`、`Hnsw` 皆已存在，但未進入 memory 路徑 | `embedding-engine/src/vector_space.rs:52`、`retrieval-engine/src/pipeline.rs:1` |
| B-05 | LLM 抽取管線無下游依賴（`intelligence-core` 僅自己與 workspace 成員表引用） | `crates/intelligence-core/Cargo.toml`、全 workspace `Cargo.toml` 掃描 |
| B-06 | 依賴方向倒置：`intelligence-core` → `memory-domain` | `crates/intelligence-core/Cargo.toml:10` |
| B-07 | 無 session/conversation 物件與 wire 操作；MCP 無 ingest/extract 字樣 | `crates/ukma-mcp/src/handlers.rs` 28 個 memory handler |
| B-08 | 九種 job 與 `Scheduler`、`BackupScheduler` 僅為結構；除 code warm-index daemon 外無驅動 loop | `memory-domain/src/jobs.rs:145`、`storage-router/src/backup.rs:67` |
| B-09 | `ukma-server` 單執行緒、`Connection: close`、無 async runtime、無 TLS / 限流 / streaming | `apps/ukma-server/src/main.rs:9` |
| B-10 | `memory-domain/src/service.rs` 142 KB god file | 檔案大小 |
| B-11 | 無 `ukma://` 命名空間、L0/L1 sidecar、`ls/tree/stat/grep` 瀏覽面 | 全庫無對應符號 |
| B-12 | 無 account/user/role/ACL/API key；身分僅來自 `x-ukma-*` header（dev profile） | `ukma-security` 12 行 |
| B-13 | 無隱私遮蔽、無 at-rest 加密 | 全庫 `encrypt` = 0 命中 |
| B-14 | 無 pack 格式、無 backup/restore 接線 | `storage-router/src/backup.rs` 未被呼叫 |
| B-15 | 無 rerank 實作、無 LLM query planning | `RerankerPort` 僅 trait |
| B-16 | 無 Web UI；VS Code 擴充僅最小骨架 | `vscode-extension/` |
| B-17 | 無 skill/rule artifact、無 context compilation、無記憶評測 harness | 全庫掃描 |
| B-18 | media 僅支援文字層 PDF，無 OCR / VLM / AV | `document-intelligence/src/domain.rs:216` |

### 1.4 未提交草稿（必須先裁決）

以下檔案存在於工作區但未提交，屬 `M9-S00` 的處理對象：

```
 M Cargo.lock, crates/{embedding-engine,intelligence-core,memory-domain,retrieval-engine,storage-router}/{Cargo.toml,src/*}
?? crates/embedding-engine/src/{openai_provider.rs,vector_space.rs}
?? crates/intelligence-core/src/{agent_hook,batch_merger,consolidation_bridge,llm_provider,memory_schema,merge_engine,react_extractor,session_hook,structured_log}.rs
?? crates/memory-domain/src/persistence.rs
?? crates/retrieval-engine/src/pipeline.rs
?? crates/storage-router/tests/
?? docs/IMPLEMENTATION_PLAN.md
```

**裁決規則：** 每個檔案必須落在 `land`（補測試後提交）、`rework`（改寫後提交）、`drop`（刪除）三種之一，記入 `docs/memory-completeness/ledger/mc-s00.yaml`。未裁決前不得開始 `M9-S01`。

---

## 2. 目標、範圍與非目標

### 2.1 目標（Definition of Complete）

一條「完整記憶管理系統」的端到端路徑必須成立：

```
agent 對話 → session 累積 → commit → LLM 抽取 → 合併/去重 → 持久化記憶
   → 背景 TTL/FSRS/consolidation → 混合檢索（倒排 + ANN + rerank）
   → L0/L1 漸進揭露 → 組裝進 context → 可瀏覽/可匯出/可稽核/可還原
```

且同時滿足：多租戶隔離、隱私遮蔽、at-rest 加密、崩潰不遺失、可觀測、可評測。

### 2.2 範圍（8 個 workstream）

| WS | 名稱 | 對應阻斷項 |
|---|---|---|
| WS-A | 資料平面（持久化 / 檢索 / 索引） | B-01..B-04, B-10 |
| WS-B | 攝取與抽取（session / LLM extraction） | B-05, B-06, B-07 |
| WS-C | 執行平面（worker / job queue / scheduler） | B-08 |
| WS-D | 知識瀏覽（namespace / L0-L1 / progressive disclosure） | B-11 |
| WS-E | 治理與安全（identity / ACL / privacy / encryption） | B-12, B-13 |
| WS-F | 可攜與還原（pack / backup / cutover） | B-14 |
| WS-G | 體驗與整合（UI / agent hooks / skill-rule / media / compilation / eval） | B-15..B-18 |
| WS-H | 架構債與 runtime 硬化 | B-09, B-10 |

### 2.3 非目標

- 不追求與 OpenViking 實作等價（其為 **AGPL-3.0**，僅可作為行為對照，不得貼上原始碼）。任何借鏡必須以 ADR 記錄「行為需求」而非「原始碼來源」。
- 不追求 CodeGraph 65/65 parity 宣稱。
- 不引入 async runtime 到 core domain（見 ADR-066 決策）。
- 不將 TTL / folding 套用到 code、document、accepted TraceLink。
- 不新增第五個 domain（session 屬於 memory sub-domain，保持 §31 的四大 domain）。

---

## 3. 需求清單（REQ-MC）

每一條需求都對應到至少一個切片與可執行測試。

| REQ | 需求 | WS / 切片 | 驗收測試前綴 |
|---|---|---|---|
| REQ-MC-01 | 記憶資料在進程重啟後完整保留，且 crash 不遺失已提交變更 | A / S01 | `MC-PERSIST-*` |
| REQ-MC-02 | 記憶查詢不得隨語料線性重算；1M episodes 下 p95 可接受 | A / S02 | `MC-SCALE-*` |
| REQ-MC-03 | 支援 conversation session 的一級物件與生命週期（append → commit → archive → delete） | B / S03 | `MC-SESSION-*` |
| REQ-MC-04 | session commit 自動產生結構化記憶（≥3 類），並可 review/rollback | B / S04 | `MC-EXTRACT-*` |
| REQ-MC-05 | 九種維護 job 由常駐 worker 驅動，具 lease / retry / checkpoint / crash resume | C / S05 | `MC-JOB-*` |
| REQ-MC-06 | 記憶與文件具備 L0/L1 摘要層，可漸進揭露且標示 freshness | D / S06 | `MC-DISCLOSE-*` |
| REQ-MC-07 | 統一 `ukma://` 命名空間可 `ls/tree/stat/grep` 瀏覽（受 ACL 過濾） | D / S06 | `MC-NS-*` |
| REQ-MC-08 | account / user / role / API key 與資源級 ACL | E / S07 | `MC-ID-*` |
| REQ-MC-09 | 敏感值寫入時遮蔽、讀取時還原、具版本歷史 | E / S08 | `MC-PRIVACY-*` |
| REQ-MC-10 | at-rest 加密與金鑰輪替；未配置時明確不可用 | E / S08 | `MC-CRYPTO-*` |
| REQ-MC-11 | 知識 + 記憶 + 索引可打包匯出/匯入，且可驗證完整性 | F / S09 | `MC-PACK-*` |
| REQ-MC-12 | 定期備份、還原演練、cutover 可回滾 | F / S09 | `MC-BACKUP-*` |
| REQ-MC-13 | 檢索具 query planning（intent → typed queries）與 rerank | A / S02 + S10 | `MC-RETRIEVE-*` |
| REQ-MC-14 | Prometheus 指標、結構化日誌、tracing、記憶健康統計 | H / S11 | `MC-OBS-*` |
| REQ-MC-15 | Web Studio 與 VS Code 記憶瀏覽/編輯/diff | G / S12 | `MC-UI-*` |
| REQ-MC-16 | agent hook 生命週期（session start 注入 / turn end 抽取 / end commit）在 ≥3 個目標落地 | G / S13 | `MC-HOOK-*` |
| REQ-MC-17 | Skill / Rule 為一級 artifact，並與 procedure 生命週期串接 | G / S14 | `MC-SKILL-*` |
| REQ-MC-18 | 多媒體攝取（OCR / 影像 / 音訊 / 影片）與 VLM 描述 | G / S15 | `MC-MEDIA-*` |
| REQ-MC-19 | context compilation（wiki / 知識圖 / 日報）與記憶評測 harness | G / S16 | `MC-COMPILE-*` / `MC-EVAL-*` |
| REQ-MC-20 | HTTP runtime 支援並行、逾時、TLS、限流、串流、優雅關閉 | H / S17 | `MC-RUNTIME-*` |
| REQ-MC-21 | 移除架構債：god file 拆分、檢索單一實作、分層修正 | H / S18 | `MC-DEBT-*` |
| REQ-MC-22 | registry 擴充（35 操作 / 2 scope / 6 error / 8 event）契約閉合 | 全 / S00 + 各切片 | `MC-CONTRACT-*` |
| REQ-MC-23 | 每切片具 ledger、evidence、5 類測試與 gate 證據 | 全 | `MC-AUDIT-*` |
| REQ-MC-24 | claim level 由證據重新推導，不得人工宣告 | 全 / S00 | `MC-CLAIM-*` |

---

## 4. 架構決策（ADR）

所有 wire 級與跨 crate 決策必須先有 ACCEPTED ADR。本計畫要求新增下列 ADR（編號接續 ADR-063）：

| ADR | 標題 | 決策要點 | 阻塞切片 |
|---|---|---|---|
| ADR-064 | Session sub-domain 與對話保留契約 | session 歸入 memory domain；`memory.session_*` 命名；原始對話保留期與 `memory.diff` 稽核 | S03, S04 |
| ADR-065 | 抽取層位置 | 新增 `crates/memory-extraction`（在 domain 之上）；`intelligence-core` 回歸純 ports；刪除 `intelligence-core → memory-domain` 依賴 | S04 |
| ADR-066 | 執行模型 | **不引入 async runtime**：`ukma-worker` 以 bounded `std::thread` pool + durable job queue；LLM/HTTP 用既有 `ureq` + 逾時 | S05, S17 |
| ADR-067 | 統一命名空間與漸進揭露 | `ukma://` scheme、L0/L1 sidecar 儲存位置、freshness 欄位、`DetailLevel` 新增 `Abstract`/`Overview` | S06, S13 |
| ADR-068 | 身分與 ACL | account / user / role / API key / trusted gateway；principal 解析與 scope 派生 | S07 |
| ADR-069 | 隱私與靜態加密 | placeholder 格式、目錄版本語意、AEAD 與 `EncryptionPort`、未配置時 fail-closed | S08 |
| ADR-070 | 可攜 pack 格式 | pack 結構、manifest、digest、版本、匯入衝突策略 | S09 |
| ADR-071 | Retrieval v2 | 持久化倒排 + per-kind HNSW + RRF + rerank；`memory.search` 向後相容擴充 | S02, S10 |
| ADR-072 | Skill / Rule artifact | `SKILL.md` 等價物、rule 編譯與召回、與 procedure 的關係 | S14 |
| ADR-073 | 媒體攝取 | OCR / 影像 / 音訊 / 影片、VLM 描述策略、取代 ADR-048 的 OCR NOT_IMPLEMENTED | S15 |
| ADR-074 | 可觀測性與 SLO | 指標命名、span 邊界、健康指標、SLO 與 claim level 的關係 | S11 |
| ADR-075 | Registry 擴充治理 | 35 操作 / 2 scope / 6 error / 8 event 的核准與 v1.3.0 版本升級 | S00 |

**決策點（需 Spec Owner 裁決，不得自行假設）：**

1. `memory.session_*` 是否允許寫入原始對話全文（涉及隱私與儲存量）——建議：預設只存摘要 + artifact ref，全文需 `retention.raw=true`（ADR-064）。
2. 加密是否預設開啟——建議：預設關閉但 `system.storage_status` 明示 `encryption: unavailable`（ADR-069）。
3. 是否接受 `ureq` 阻塞式 LLM 呼叫——建議：接受，並以 worker thread + 120s 逾時隔離（ADR-066）。

---

## 5. 契約變更總表

### 5.1 操作（125 → 160，+35）

| Domain | 現有 | 新增 | 合計 | 新增操作 |
|---|---|---|---|---|
| code | 33 | 0 | 33 | — |
| document | 17 | 1 | 18 | `document.describe_media` |
| memory | 28 | 17 | 45 | `memory.session_append/get/list/commit/delete`、`memory.extract`、`memory.review_extraction`、`memory.diff`、`memory.refresh_summary`、`memory.privacy_upsert/get/activate/scan`、`memory.skill_register`、`memory.skill_list`、`memory.rule_compile`、`memory.compile_context` |
| traceability | 13 | 0 | 13 | — |
| system | 5 | 17 | 22 | `system.list_jobs`、`system.run_job`、`system.storage_status`、`system.namespace_ls/tree/stat/grep`、`system.account_create/list`、`system.user_create/list`、`system.acl_grant/revoke`、`system.key_issue/revoke`、`system.pack_export/import` |
| pro | 29 | 0 | 29 | — |
| **合計** | **125** | **35** | **160** | |

**重用而非新增**（避免表面膨脹）：

- job 查詢/取消重用既有 `system.get_job` / `system.cancel_job`。
- 單筆 L0/L1 讀取重用 `memory.retrieve`（`DetailLevel::Abstract` / `Overview`）。
- 備份重用 `system.pack_export`（`kind: backup`）＋ `Cutover`。

### 5.2 Scope（24 → 26）

| Scope | 用途 | 理由 |
|---|---|---|
| `memory:session_manage` | session 列表 / 封存 / 刪除 | 原始對話比衍生記憶更敏感，不應與 `memory:write` 同權 |
| `system:key_admin` | account / user / key / ACL 管理 | 不與 `system:manage`（指標/設定）混用 |

### 5.3 Error code（37 → 43）

| Code | 觸發 |
|---|---|
| `EXTRACTION_FAILED` | 抽取管線在 schema 驗證後仍無法產生合法結果 |
| `PACK_FORMAT_UNSUPPORTED` | pack 版本不支援 |
| `PACK_INTEGRITY_FAILED` | pack digest 不符 |
| `PRIVACY_CONFIG_INVALID` | placeholder 目標不存在或型別不符 |
| `RATE_LIMITED` | 超過 principal 配額 |
| `ENCRYPTION_UNAVAILABLE` | 要求加密但金鑰/後端未配置 |

### 5.4 Event（35 → 43）

`memory.session.committed`、`memory.session.archived`、`memory.session.deleted`、`memory.extraction.completed`、`memory.extraction.failed`、`memory.summary.refreshed`、`memory.privacy.updated`、`system.pack.completed`。

重用（不新增）：`memory.skill_register` 沿用既有 `memory.procedure.candidate`；`document.describe_media` 沿用既有 `document.ingest.accepted`。

未綁定到單一操作的兩個 error 由 runtime 層使用：`RATE_LIMITED`（S17 限流）、`ENCRYPTION_UNAVAILABLE`（S08 加密未配置時 fail-closed）。

> 每個 event 需 11 欄位（§40.6）＋封閉 payload schema；`memory.session.deleted` 必須帶 tombstone 與 `deletion_ledger_ref`。

### 5.5 向後相容

- `memory.search` 只**新增可選欄位**（`plan: bool`、`rerank: "auto"|"off"`、`namespaces: string[]`）；既有請求語意不變，預設值等於 v1.2.3 行為。
- `DetailLevel` 新增 `Abstract` / `Overview` 枚舉值：舊 client 不會送出，送出時舊 server 會回 `INVALID_ARGUMENT`（版本化錯誤，符合 §31.2）。
- 所有新增操作以 `api_major: 1` 註冊，`operation_uri` 為 `ukma.<domain>.<op>.v1`。

---

## 6. 切片規格（S00–S18）

> 每個切片固定輸出：程式碼、Rust 測試（positive / negative / authorization / version / failure 五類）、`docs/memory-completeness/ledger/mc-sNN.yaml`、gate 輸出。估算單位為 person-day（pd）。

### WS-A 資料平面

#### M9-S00 — 基線裁決與 registry 擴充骨架（3 pd）

- **目標**：讓後續切片有可提交的乾淨基線與可註冊的表面。
- **交付物**：
  - `docs/memory-completeness/ledger/mc-s00.yaml`（§1.4 每個檔案的 land / rework / drop 決策 + 理由）。
  - ADR-075（registry 擴充治理）、spec 版本 `1.3.0` 宣告。
  - `contracts/api/{operation,scope,error}-registry.yaml` 的**空骨架**（新增條目先 `status: proposed`，不進 codegen）。
  - `.github/workflows/phase9-gates.yml`（先只跑既有 gate）。
- **驗收**：`cargo fmt/check/clippy/test` 全綠；`ukma-contract-check` 仍為 9404/0；`plan.yaml` 與本文件一致（`MC-AUDIT-01`）。
- **回滾**：純文件 + CI，不改 runtime。

#### M9-S01 — 持久化 runtime 接線（12 pd）

- **目標**：REQ-MC-01。記憶從 `BTreeMap` 變成 profile 驅動的持久化服務。
- **交付物**：
  - `crates/ukma-mcp/src/handlers.rs`：`Services::from_profile(ProfileConfig)`；保留 `in_memory()` 僅給測試。
  - `crates/memory-domain/src/service.rs`：`with_storage(Arc<StorageRouter>)`、`restore()`、`flush()`、scope 分區載入（不得一次載入全部 tenant）。
  - `crates/memory-domain/src/persistence.rs`：`PersistedState` 版本化（`schema_version` + migration hook）。
  - `crates/ukma-cli/src/setup/daemon.rs`：`ukma daemon start --worker` 不重複開啟 writer（單一 writer）。
  - 新增 `contracts/api` 操作 `system.storage_status`（SYS-06）：回報 active profile、adapters、lag、`encryption` 狀態。
- **驗收**：`MC-PERSIST-01..06`（kill -9 後 restore、outbox replay、ETag 保留、跨進程單 writer、schema migration、foreign scope 不可見）。
- **風險**：全量載入造成啟動延遲 → 以 `scope` 分區 + 冷啟動上限緩解。
- **回滾**：`ProfileConfig::in_memory()` 一行切回。

#### M9-S02 — Retrieval v2（12 pd）

- **目標**：REQ-MC-02、REQ-MC-13（前半）。消除每次查詢 O(N) 重算。
- **交付物**：
  - `crates/indexing-engine`：持久化倒排索引（postings 落 `MetadataPort`/`ArtifactPort`，含 generation 與 fingerprint）。
  - `crates/embedding-engine/src/vector_space.rs`：per-kind HNSW 的 save/load（generation 化），已存在的 `VectorSpaceManager` 接上 `VectorPort`。
  - `crates/memory-domain/src/search.rs`：只 embed query；候選由倒排 + HNSW 供給；RRF 統一走 `retrieval-engine/pipeline`。
  - `memory.search` 新增可選 `rerank` / `namespaces`（ADR-071）。
- **驗收**：`MC-SCALE-01..05`（1M episodes p95、recall@10 ≥ 0.9、索引 generation 切換原子性、embedding 缺失→`partial` 而非零結果、`MAX_CANDIDATES` 不再被常態觸發）。
- **回滾**：索引可重建（derived projection），`memory.search` 舊路徑以 feature flag 保留一個版本。

### WS-B 攝取與抽取

#### M9-S03 — Session sub-domain（12 pd）

- **目標**：REQ-MC-03。
- **交付物**：
  - `crates/memory-domain/src/session.rs`：`Session`、`Turn`、`Archive`、`RetentionPolicy`、`SessionState`（ACTIVE → ARCHIVED → DELETED）。
  - 5 個操作：`memory.session_append`（冪等 append）、`memory.session_get`、`memory.session_list`（cursor）、`memory.session_commit`（同步 archive + 非同步抽取 job）、`memory.session_delete`（tombstone + deletion ledger）。
  - storage：`mem/session/{id}`、`mem/session/{id}/turn/{n}`、archive 為 artifact。
- **驗收**：`MC-SESSION-01..08`（append 冪等、順序、跨 agent 隔離、commit 產生 archive_uri + job_id、delete 後不可讀但審計可見、retention 邊界、`memory.diff` 可讀、錯誤碼閉集）。
- **依賴**：S01、ADR-064。

#### M9-S04 — 抽取管線啟用與分層修正（20 pd）

- **目標**：REQ-MC-04。
- **交付物**：
  - 新 crate `crates/memory-extraction`：自 `intelligence-core` 搬入 `llm_provider`、`memory_schema`、`react_extractor`、`merge_engine`、`batch_merger`、`session_hook`、`consolidation_bridge`；依賴 `memory-domain` + `embedding-engine`。
  - `intelligence-core` 只留 ports（`agent_hook`、`structured_log`），移除 `memory-domain` 依賴。
  - 3 個操作：`memory.extract`（job）、`memory.review_extraction`（accept/reject diff）、`memory.diff`（read）。
  - Memory type schema YAML registry（profile / preferences / entities / events / cases / trajectories / experiences）＋ `ExtractionConfig`。
  - `UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL` 設定；`NullLlm` 為測試預設，缺模型時 fail-closed 回 `MODEL_UNAVAILABLE`。
- **驗收**：`MC-EXTRACT-01..10`（mock LLM：3 類以上記憶、merge 去重、schema 拒絕、tool-call 迴圈上限、時間/成本上限、review 後才 promote、rollback、跨語言輸出、缺模型 fail-closed、抽取失敗不污染既有記憶）。
- **依賴**：S03、ADR-065。
- **風險**：LLM 供應商 tool-use 不一致 → 只支援 OpenAI-compatible，抽象 `LlmProvider`。

### WS-C 執行平面

#### M9-S05 — Worker 與 durable job queue（15 pd）

- **目標**：REQ-MC-05。
- **交付物**：
  - 新 crate `crates/ukma-worker`：bounded thread pool、`Scheduler` 驅動 9 種 `JobKind`、lease/fencing/retry/backoff/dead-letter/checkpoint 持久化。
  - `ukma worker --once|--loop`、`ukma daemon start --worker`；`ukma-server --worker`。
  - 2 個操作：`system.list_jobs`、`system.run_job`（admin）。
  - 崩潰恢復：重啟後從 checkpoint 續跑，不重複已提交副作用。
- **驗收**：`MC-JOB-01..08`（9 job 各一、lease 互斥、fencing 過期、retry 上限、dead-letter、checkpoint resume、tenant 隔離、worker 停止時 graceful drain）。
- **依賴**：S01、ADR-066。

### WS-D 知識瀏覽

#### M9-S06 — 漸進揭露與 `ukma://` 命名空間（15 pd）

- **目標**：REQ-MC-06、REQ-MC-07。
- **交付物**：
  - Sidecar 模型：`abstract` / `overview` 以 artifact 儲存，metadata 記 `freshness{total_entries, sampled_entries, pending_child_changes}`。
  - `memory.refresh_summary`（admin，可 async job）＋ `memory.retrieve` 的 `DetailLevel::{Abstract, Overview}`。
  - `crates/ukma-mcp/src/namespace.rs`：`ukma://` 解析（`tenant/project/...`）→ 各 domain 查詢；4 個 system 操作 `namespace_ls/tree/stat/grep`。
  - 瀏覽一律先過 ACL / scope，再回傳；不得洩漏跨 project 存在性。
- **驗收**：`MC-DISCLOSE-01..05`、`MC-NS-01..06`（ls 隱藏內部 sidecar、tree 深度上限、grep 只掃可見範圍、stat 不洩漏大小/存在性、freshness 正確標示、未授權回 NOT_FOUND）。
- **依賴**：S01、S02、ADR-067。

### WS-E 治理與安全

#### M9-S07 — 身分、角色與 ACL（14 pd）

- **目標**：REQ-MC-08。
- **交付物**：
  - `crates/ukma-security`（目前 12 行）實作：`Principal`、`Account`、`User`、`Role{Root,Admin,User}`、`ApiKey`（雜湊儲存）、`AclGrant`（prefix + actions）。
  - 8 個 system 操作：`account_create/list`、`user_create/list`、`acl_grant/revoke`、`key_issue/revoke`。
  - `ScopeResolver` 由 key 派生 tenant/project/principal/scopes；trusted-gateway 模式需 `root_api_key` 驗證，`X-*-Role: root` 一律拒絕。
- **驗收**：`MC-ID-01..10`（金鑰只顯示一次、撤銷即失效、root 不可用於資料面、跨 account 隔離、ACL 允許/拒絕、role 提升拒絕、trusted header 無 key 拒絕、審計事件）。
- **依賴**：S01、ADR-068。

#### M9-S08 — 隱私遮蔽與 at-rest 加密（16 pd）

- **目標**：REQ-MC-09、REQ-MC-10。
- **交付物**：
  - 新 crate `crates/ukma-privacy`：規則偵測（正則集 + `custom_rules` + `never_mask`）、placeholder `{{ukma:privacy:{category}:{key}:{field}}}`、目錄 `current` + `history/version_N`。
  - 寫入路徑（session turn、skill、memory summary）遮蔽；讀取路徑 `raw=true` 還原；未解析 placeholder 保留並回報 notice。
  - 新 crate `crates/ukma-crypto`：AEAD（`chacha20poly1305`），`EncryptionPort` 進 `storage-ports`，adapters 包裝；金鑰輪替。
  - 4 個 memory 操作：`privacy_upsert/get/activate/scan`。
- **驗收**：`MC-PRIVACY-01..07`、`MC-CRYPTO-01..05`（偵測/遮蔽/還原/版本切換/未解析保留/短值不快取/跨使用者不還原、加密後檔案不可讀、輪替後舊資料可讀、缺金鑰 fail-closed、明文不落盤）。
- **依賴**：S03、S07、ADR-069。

### WS-F 可攜與還原

#### M9-S09 — Pack 與備份/還原（10 pd）

- **目標**：REQ-MC-11、REQ-MC-12。
- **交付物**：
  - 新 crate `crates/ukma-pack`：manifest（`spec_version` / `created_by` / `counts` / `digest`）、知識 + 記憶 + 索引打包、串流匯入、衝突策略（`skip|overwrite|rename`）。
  - 2 個 system 操作：`pack_export`、`pack_import`。
  - `BackupScheduler` 接上 worker（每日 + retention），`Cutover` 提供 rollback drill。
- **驗收**：`MC-PACK-01..07`、`MC-BACKUP-01..04`（round-trip 等價、digest 不符拒絕、版本不支援拒絕、匯入中斷可續、備份還原後 revision 一致、rollback 可用、加密 pack 需金鑰）。
- **依賴**：S01、S08、ADR-070。

### WS-G 體驗與整合

#### M9-S10 — Query planning 與 rerank（8 pd）

- **目標**：REQ-MC-13。
- **交付物**：`crates/memory-extraction/src/query_plan.rs`（intent → 0..N typed queries，0 queries 即不檢索）；`RerankerPort` 的 ONNX/遠端實作；`memory.search.plan=true` 時回 `query_plan` 與 `query_results`。
- **驗收**：`MC-RETRIEVE-01..06`（chitchat 回 0 query、多 query 合併去重、rerank 失敗回退 vector、score threshold、延遲上限、關閉時等同 v1 行為）。
- **依賴**：S02、S04。

#### M9-S11 — 可觀測性（6 pd）

- **目標**：REQ-MC-14。
- **交付物**：`GET /metrics`（Prometheus，重用 `MetricsRegistry::prometheus_text`）、擴充既有 `system.metrics`（新增健康/診斷欄位，不新增操作）、span（`trace_id` 貫穿 gateway）、記憶健康（hotness / FSRS histogram / trust 分布）、結構化 JSON log。
- **驗收**：`MC-OBS-01..05`（指標格式可被 Prometheus 解析、span 覆蓋 5 類操作、健康統計正確、log 可解析、無 PII）。
- **依賴**：S01。

#### M9-S12 — Web Studio 與 VS Code 記憶瀏覽（16 pd）

- **目標**：REQ-MC-15。
- **交付物**：`web-studio/`（唯讀 Dashboard → 記憶瀏覽/編輯/diff/review）、`vscode-extension`（memory tree + context preview + review panel）。
- **驗收**：`MC-UI-01..06`（瀏覽、編輯走 etag、diff 呈現、review 決策、權限過濾、無 XSS）。
- **依賴**：S01、S06、S10。

#### M9-S13 — Agent hook 生命週期（10 pd）

- **目標**：REQ-MC-16。
- **交付物**：hook 協定（session start / turn end / session end / error）＋ Claude Code、Copilot、Codex 三個目標的 plugin 實作（重用 `agent_hook.rs`）；安裝器產生 `hooks` 與 `mcp.json`。
- **驗收**：`MC-HOOK-01..06`（start 注入 top-k、turn end 抽取、end commit、hook 失敗不阻斷 agent、逾時保護、設定可重跑 no-op）。
- **依賴**：S03、S04、S05。

#### M9-S14 — Skill / Rule artifact（10 pd）

- **目標**：REQ-MC-17。
- **交付物**：`memory.skill_register/list`、`memory.rule_compile`；skill 以 `ukma://.../skills/{name}/SKILL.md` 儲存並進 L0/L1；rule 編譯為可召回條件；procedure `activate` 可引用 skill。
- **驗收**：`MC-SKILL-01..07`（註冊/列舉/版本、rule 編譯與召回、procedure 連結、權限、刪除 tombstone、跨語言）。
- **依賴**：S06。

#### M9-S15 — 多媒體攝取（12 pd）

- **目標**：REQ-MC-18。
- **交付物**：OCR（Tesseract/外部服務，feature-gated）、影像/音訊/影片轉錄與 VLM 描述；`document.describe_media`；不可用時回 `CAPABILITY_UNAVAILABLE`（不得靜默）。
- **驗收**：`MC-MEDIA-01..06`（OCR 文字進索引、VLM 描述可檢索、不可用時明確錯誤、大小限制、格式白名單、成本上限）。
- **依賴**：S06、ADR-073。

#### M9-S16 — Context compilation 與記憶評測（14 pd）

- **目標**：REQ-MC-19。
- **交付物**：`memory.compile_context`（wiki / 知識圖 / 日報，產出 artifact）；`tools/memory-eval`（LoCoMo / LongMemEval 格式 adapter + 報告）；`benchmark/` 內可重跑腳本。
- **驗收**：`MC-COMPILE-01..04`、`MC-EVAL-01..04`（編譯輸出可追溯來源、評測可重跑、報告記錄模型與設定、無誇大宣稱）。
- **依賴**：S04、S10。

### WS-H 架構債與 runtime 硬化

#### M9-S17 — HTTP runtime 硬化（12 pd）

- **目標**：REQ-MC-20。
- **交付物**：bounded thread-per-connection pool、請求逾時、body 大小上限、TLS（rustls，feature）、per-principal 限流（`RATE_LIMITED`）、NDJSON 串流（job progress）、graceful shutdown、`Connection` keep-alive。
- **驗收**：`MC-RUNTIME-01..07`（併發、逾時、超大 body、TLS 握手、限流、串流不中斷、shutdown 不丟請求）。
- **依賴**：S01、S07。

#### M9-S18 — 架構債清理（8 pd）

- **目標**：REQ-MC-21。
- **交付物**：`memory-domain/src/service.rs` 拆分（`svc/working.rs`、`svc/episodic.rs`、`svc/semantic.rs`、`svc/procedure.rs`、`svc/admin.rs`）；刪除重複檢索路徑；`intelligence-core` 分層修正完成；`ukma-code-runtime` deprecation 收尾。
- **驗收**：`MC-DEBT-01..04`（無 >2k 行檔案、單一檢索實作、`cargo tree` 無倒置依賴、行為等價測試全綠）。
- **依賴**：S01、S02、S04。

---

## 7. 依賴圖、排程與人力

### 7.1 依賴 DAG

```
S00 ─┬─ S01 ─┬─ S02 ─┬─ S10 ─┬─ S16
     │       │       │       └─ S12
     │       │       └─ S06 ─┬─ S14
     │       │               └─ S15
     │       ├─ S03 ─┬─ S04 ─┘
     │       │       └─ S08
     │       ├─ S05 ─┴─ S13
     │       ├─ S07 ─┬─ S08
     │       │       └─ S17
     │       └─ S09
     └─ S11
S18 依賴 S01, S02, S04
```

### 7.2 關鍵路徑

`S00 → S01 → S03 → S04 → S10 → S16`（54 pd）

### 7.3 資源配置

| 人力 | 預估日曆時間 | 說明 |
|---|---|---|
| 1 名全職 | ≈ 225 pd ≈ 46 週 | 不可行，建議至少 3 人 |
| 3 名並行 | ≈ 16–18 週 | S01/S02/S03 可三人並行起步 |
| 4 名並行 | ≈ 13–15 週 | 需 1 名專職 Gate Runner |

### 7.4 里程碑

| 里程碑 | 內容 | 完成判準 |
|---|---|---|
| M9-M1（可用） | S00–S05 | 重啟不遺失、session→抽取→背景 job 端到端 |
| M9-M2（可治理） | S06–S09 | 可瀏覽、多租戶、隱私加密、可匯出還原 |
| M9-M3（可交付） | S10–S18 | 檢索品質、UI、hook、skill、media、評測、硬化 |

---

## 8. 測試與閘門矩陣

### 8.1 每切片固定五類測試

| 類別 | 要求 |
|---|---|
| positive | 正常路徑至少 1 條，經**公開 API**（`ukma-mcp` gateway） |
| negative | 非法輸入 / schema 缺欄 / 未知版本 |
| authorization | 缺 scope → `FORBIDDEN`；跨 scope → `NOT_FOUND`（不得洩漏存在性） |
| version | `api_major` / `operation_uri` / schema 版本 |
| failure | 後端不可用、逾時、部分失敗、冪等重放 |

### 8.2 必跑命令（每個切片結束與每個 PR）

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo run -p ukma-contract-check
cargo run -p ukma-wire-schema -- --check
cargo test -p ukma-integration --test coverage_matrix
cargo test -p ukma-integration --test claim_level
```

### 8.3 Phase 9 專屬 gate

| Gate | 內容 | 證據 |
|---|---|---|
| `G-MC0` | 基線裁決完成，工作區乾淨 | `ledger/mc-s00.yaml` |
| `G-MC1` | 持久化 + crash recovery | `evidence/s01/*.txt` |
| `G-MC2` | 1M episodes p95 與 recall | `evidence/s02/bench.json` |
| `G-MC3` | session → extraction 端到端 | `evidence/s03-04/e2e.txt` |
| `G-MC4` | worker 9 jobs + crash resume | `evidence/s05/*.txt` |
| `G-MC5` | namespace / disclosure ACL 不洩漏 | `evidence/s06/*.txt` |
| `G-MC6` | identity / privacy / crypto | `evidence/s07-08/*.txt` |
| `G-MC7` | pack round-trip + restore drill | `evidence/s09/*.txt` |
| `G-MC8` | contract closure（160 ops / 26 scopes / 43 errors / 43 events） | `contract-check` 輸出 |
| `G-MC9` | claim level 由證據推導仍為 true | `claim_level` 輸出 |

---

## 9. 可追蹤與稽核設計

### 9.1 三層追蹤

| 層 | 檔案 | 用途 |
|---|---|---|
| 需求層 | 本文件 §3 | 人可讀的需求與驗收對應 |
| 計畫層 | `docs/memory-completeness/plan.yaml` | 機器可讀：slice / task / status / deps / evidence / gate |
| 執行層 | `docs/memory-completeness/ledger/mc-sNN.yaml` | 每切片的實際變更、測試、授權、review（仿 Phase 7 ledger 格式） |

### 9.2 Ledger 必要欄位（每個切片）

```yaml
slice_id: M9-S01
adr: [ADR-066]
base_commit: "92a2617"
changes:
  - kind: add | modify | remove | deviation
    path: crates/memory-domain/src/persistence.rs
    rationale: "..."
contract:
  operations_added: [system.storage_status]
  scopes_added: []
  errors_added: []
  events_added: []
  registry_counts: {memory: 28, system: 6, total: 126}
tests:
  positive: [MC-PERSIST-01]
  negative: [MC-PERSIST-02]
  authorization: [MC-PERSIST-03]
  version: [MC-PERSIST-04]
  failure: [MC-PERSIST-05]
evidence:
  - docs/memory-completeness/evidence/s01/cargo-test.txt
  - docs/memory-completeness/evidence/s01/kill9-restore.txt
license:
  new_dependencies: []
review:
  owner: ""
  status: pending
```

### 9.3 狀態機

`proposed → ready → in_progress → implemented → verified → done`
`blocked` 需附 `blocked_reason`；`verified` 表示 gate 證據存在；`done` 表示 ledger review 通過。

### 9.4 查詢範例（session DB）

```sql
-- 可開工切片
SELECT t.slice_id, t.title FROM plan_tasks t
WHERE t.status IN ('proposed','ready')
  AND NOT EXISTS (
    SELECT 1 FROM plan_deps d JOIN plan_tasks dep ON d.depends_on = dep.slice_id
    WHERE d.slice_id = t.slice_id AND dep.status <> 'done'
  );

-- 宣稱 done 但缺證據
SELECT t.slice_id FROM plan_tasks t
WHERE t.status = 'done' AND (t.evidence_path IS NULL OR t.evidence_path = '');
```

---

## 10. 風險登錄

| 風險 | 機率 | 影響 | 緩解 |
|---|---|---|---|
| LLM tool-use 格式不一致 | 高 | S04 延期 | 只支援 OpenAI-compatible；`NullLlm` 可測；schema 驗證在本地 |
| 1M episodes HNSW 品質不足 | 中 | S02 延期 | 先 brute-force fallback；`recall@10` gate；可換 `usearch` |
| 加密與既有 adapter 語意衝突 | 中 | S08 延期 | `EncryptionPort` 為 optional capability；未配置 fail-closed |
| 40+ 新操作讓 registry 審核成本爆增 | 高 | 全體延期 | 分批（S00 骨架 → 每切片只新增自己的 op）；`system:key_admin` 等集中於 S07 |
| 單一 writer 與 worker 競爭 | 中 | 資料不一致 | fencing token + lease；worker 只做 owner-scoped 工作 |
| 未提交草稿與新計畫衝突 | 高 | S01 起點錯亂 | S00 強制裁決，`drop` 需記錄理由 |
| AGPL 污染 | 中 | 法務 | 只記錄行為需求；NOTICE 不含 OpenViking 程式碼 |
| 時間不足導致半成品宣稱 | 高 | 信譽 | claim level 由證據推導；未過 gate 一律 `partial` |

---

## 11. Definition of Done

### 11.1 每個切片

1. 五類測試存在且實際執行通過。
2. `ledger/mc-sNN.yaml` 完整（changes / contract / tests / evidence / review）。
3. 對應 gate 證據寫入 `docs/memory-completeness/evidence/`。
4. `plan.yaml` 與 session DB 狀態同步。
5. 未破壞 §0.2 任何不變式。

### 11.2 整體（Phase 9 完成）

1. 160 操作全部註冊且 `contract-check` 0 failed。
2. `kill -9` 後記憶與 job 可續跑，資料不遺失。
3. 1M episodes p95 與 recall gate 通過並記錄量測方法與未量測項目。
4. 一次 session commit 自動產生 ≥3 類記憶，且可 review / rollback / diff。
5. 九種背景 job 可由常駐 worker 驅動並 crash resume。
6. 多租戶 + ACL + 隱私遮蔽 + 加密在 E2E 被證明（含拒絕路徑）。
7. pack round-trip 與 backup/restore drill 通過。
8. Web Studio 與至少 3 個 agent hook 端到端可用。
9. `claim_level` 由證據重新推導為 `production_ready = true`（或誠實維持 false 並記錄缺口）。

---

## 附錄 A — 新增操作 §41.1 十五欄位草案

> 完整表格見 `docs/memory-completeness/plan.yaml` 的 `operations:` 區塊。以下為關鍵操作樣板。

| operation_id | scopes | state_machine | idempotency | concurrency | errors（新增者） | events | ports | test |
|---|---|---|---|---|---|---|---|---|
| `memory.session_append` | `memory:write` | create_or_append | required | optimistic_etag | INVALID_ARGUMENT, CROSS_SCOPE_DENIED | [] | MetadataStore, OutboxPort | MAPI-29 |
| `memory.session_commit` | `memory:write` | job_submit | required | not_applicable | EXTRACTION_FAILED, RESOURCE_LIMIT | `memory.session.committed`, `memory.session.archived` | MetadataStore, ArtifactStore, OutboxPort | MAPI-32 |
| `memory.session_delete` | `memory:session_manage` | delete_tombstone | required | not_applicable | DELETION_BLOCKED, ALREADY_DELETED | `memory.session.deleted` | MetadataStore, OutboxPort | MAPI-33 |
| `memory.extract` | `memory:write` | job_submit | required | not_applicable | EXTRACTION_FAILED, MODEL_UNAVAILABLE | `memory.extraction.completed` | MetadataStore, ArtifactStore | MAPI-34 |
| `memory.review_extraction` | `memory:review` | review | required | optimistic_etag | ETAG_MISMATCH, POLICY_DENIED | `memory.extraction.completed` | MetadataStore, OutboxPort | MAPI-35 |
| `memory.diff` | `memory:read` | read_only | not_required | immutable_snapshot | NOT_FOUND | [] | MetadataStore, ArtifactStore | MAPI-36 |
| `memory.refresh_summary` | `memory:manage` | job_submit | required | generation_publish | RESOURCE_LIMIT | `memory.summary.refreshed` | MetadataStore, ArtifactStore | MAPI-37 |
| `memory.privacy_upsert` | `memory:manage` | upsert_versioned | required | optimistic_etag | PRIVACY_CONFIG_INVALID | `memory.privacy.updated` | MetadataStore, OutboxPort | MAPI-38 |
| `memory.skill_register` | `memory:procedure_write` | create | required | immutable_snapshot | INVALID_ARGUMENT | `memory.procedure.candidate` | MetadataStore, ArtifactStore | MAPI-42 |
| `document.describe_media` | `document:analyze` | job_submit | required | not_applicable | UNSUPPORTED_MEDIA_TYPE, CAPABILITY_UNAVAILABLE | `document.ingest.accepted` | ArtifactStore, MetadataStore | DAPI-18 |
| `system.storage_status` | `system:read` | read_only | not_required | immutable_snapshot | ENCRYPTION_UNAVAILABLE | [] | MetadataStore | SYS-06 |
| `system.list_jobs` | `system:read` | read_only | not_required | immutable_snapshot | [] | [] | MetadataStore | SYS-07 |
| `system.namespace_ls` | `system:read` | read_only | not_required | immutable_snapshot | NOT_FOUND | [] | MetadataStore, ArtifactStore | SYS-09 |
| `system.account_create` | `system:key_admin` | create | required | not_applicable | POLICY_DENIED | [] | MetadataStore, OutboxPort | SYS-13 |
| `system.key_issue` | `system:key_admin` | create | required | not_applicable | POLICY_DENIED | [] | MetadataStore | SYS-16 |
| `system.pack_export` | `system:manage` | job_submit | required | not_applicable | PACK_INTEGRITY_FAILED | `system.pack.completed` | ArtifactStore, MetadataStore | SYS-20 |
| `system.pack_import` | `system:manage` | job_submit | required | not_applicable | PACK_FORMAT_UNSUPPORTED, PACK_INTEGRITY_FAILED | `system.pack.completed` | MetadataStore, ArtifactStore, OutboxPort | SYS-21 |

## 附錄 B — 需求 → 切片 → 操作 → 測試 追溯

| REQ | 切片 | 主要操作 | 測試前綴 | Gate |
|---|---|---|---|---|
| REQ-MC-01 | S01 | `system.storage_status` | MC-PERSIST | G-MC1 |
| REQ-MC-02 | S02 | `memory.search`(v2) | MC-SCALE | G-MC2 |
| REQ-MC-03 | S03 | `memory.session_*` | MC-SESSION | G-MC3 |
| REQ-MC-04 | S04 | `memory.extract` / `review_extraction` / `diff` | MC-EXTRACT | G-MC3 |
| REQ-MC-05 | S05 | `system.list_jobs` / `run_job` | MC-JOB | G-MC4 |
| REQ-MC-06 | S06 | `memory.refresh_summary` / `memory.retrieve` | MC-DISCLOSE | G-MC5 |
| REQ-MC-07 | S06 | `system.namespace_*` | MC-NS | G-MC5 |
| REQ-MC-08 | S07 | `system.account_*` / `user_*` / `acl_*` / `key_*` | MC-ID | G-MC6 |
| REQ-MC-09 | S08 | `memory.privacy_*` | MC-PRIVACY | G-MC6 |
| REQ-MC-10 | S08 | `system.storage_status`（加密狀態） | MC-CRYPTO | G-MC6 |
| REQ-MC-11 | S09 | `system.pack_*` | MC-PACK | G-MC7 |
| REQ-MC-12 | S09 | worker backup job | MC-BACKUP | G-MC7 |
| REQ-MC-13 | S02/S10 | `memory.search.plan` | MC-RETRIEVE | G-MC2 |
| REQ-MC-14 | S11 | `system.metrics` / `system.diagnostics` | MC-OBS | G-MC9 |
| REQ-MC-15 | S12 | HTTP + UI | MC-UI | G-MC9 |
| REQ-MC-16 | S13 | hooks | MC-HOOK | G-MC9 |
| REQ-MC-17 | S14 | `memory.skill_*` / `rule_compile` | MC-SKILL | G-MC9 |
| REQ-MC-18 | S15 | `document.describe_media` | MC-MEDIA | G-MC9 |
| REQ-MC-19 | S16 | `memory.compile_context` / `tools/memory-eval` | MC-COMPILE / MC-EVAL | G-MC9 |
| REQ-MC-20 | S17 | HTTP runtime | MC-RUNTIME | G-MC9 |
| REQ-MC-21 | S18 | 內部重構 | MC-DEBT | G-MC9 |
| REQ-MC-22 | 全 | registry | MC-CONTRACT | G-MC8 |
| REQ-MC-23 | 全 | ledger | MC-AUDIT | 全 gate |
| REQ-MC-24 | 全 | claim_level | MC-CLAIM | G-MC9 |

## 附錄 C — 執行入口

```bash
# 1) 基線裁決
cat docs/memory-completeness/ledger/mc-s00.yaml

# 2) 可開工切片
#    使用 §9.4 的第 1 條查詢

# 3) 每切片收尾
./scripts/phase9-gate.ps1 -Slice M9-S01     # 待 S00 建立

# 4) 契約閉合
cargo run -p ukma-contract-check

# 5) 狀態同步
#    更新 docs/memory-completeness/plan.yaml 與 session DB
```
