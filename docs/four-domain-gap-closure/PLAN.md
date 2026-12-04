# Phase 11 實作計畫——四域缺口閉合（agent memory · code · document · knowledge）

> 機器可讀版：`plan.yaml`（唯一追蹤來源；本檔為 human-readable）
> 輸入：`GAP_ANALYSIS.md`（2026-12-04，基線 = Phase 10 收口）
> 狀態詞彙：`proposed | ready | in_progress | implemented | verified | done | blocked`；`deferred` = 外部依賴
> 一個切片 `done` 僅當其 gate 命令通過 **且** ledger 條目＋evidence 目錄存在（INV-10：claim 由證據推導，不宣告）

## 1. 目標

閉合四域的 11 個真實缺口（P0×2、P1×5、P2×4），並確保 `GAP_ANALYSIS.md` §6 的設計邊界與 non-goals 不被打破：

1. domain 保持 model-free（ADR-065）——LLM 只經 composition 層 adapter 到達；
2. 缺失後端／引擎／授權 ⇒ fail closed（`UNAVAILABLE_ADAPTER` / `CAPABILITY_UNAVAILABLE` / `MODEL_UNAVAILABLE`），永不靜默 degrade 或假 provider（INV-06）；
3. 租戶／項目隔離、單一 writer owner（fencing）、etag CAS、冪等鍵、outbox 語義、錯誤碼封閉集（INV-07）；
4. 不新增第三方 dependency 或 crate（SBOM Ed25519 簽章約束；新 adapter 重用 workspace 內現有 crate，如 `ureq`）。

## 2. 基線（S11-S00 固定）

- 177 操作 / 29 scope / 47 錯誤碼 / 51 事件（spec 1.4.0，SCHEMA_CLOSED；`operation-registry.yaml`）
- 141 suites / 1800 tests / 0 failed；`ukma-contract-check` 13240 / 0 failed
- 38 workspace crates（desktop 為獨立 workspace，INV-15）
- 未閉合外部項：M9-S16-T8（發布版語料授權，S10-S13 記錄為 deferred）

## 3. Non-goals（明確不做；見 GAP_ANALYSIS.md §6）

managed/SaaS（ADR-088）、GPU/cuVS、SAST/DAST、build/test 執行、ONNX runtime/權重打包、新增第三方 dependency/crate。

## 4. Workstreams（相互獨立，可並行）

| WS | 主題 | 切片 |
|---|---|---|
| WS-A | code／持久化／LLM | S11-S00、S11-S01、S11-S03 |
| WS-B | agent surface | S11-S02、S11-S05 |
| WS-C | backend／媒體 | S11-S04、S11-S06 |
| WS-D | document／knowledge | S11-S08、S11-S09、S11-S10 |
| WS-E | eval／infrastructure | S11-S07、S11-S11、S11-S12 |

## 5. ADRs（新；編號自 ADR-089；本 phase 開始前須全部 adjudicated）

| ADR | 標題 | blocks |
|---|---|---|
| ADR-089 | Phase 11 registry expansion governance（估算 183 ops / 31 scopes / 49 errors / 56 events；最終數由 S11-S12 adjudicate） | S11-S12 |
| ADR-090 | 預設 LLM provider adapter（僅在 `ukma-composition`；ADR-065 保持；重用 `ureq`；無新第三方 dependency；未設定 ⇒ fail closed） | S11-S01 |
| ADR-091 | 跨 agent 捕捉（native hook 優先；無 native 者以 MCP fallback capture：session pin＋turn-boundary 判定；per-target 模式回報） | S11-S02 |
| ADR-092 | 持久共享 code graph（revision-keyed 持久化於 Profile B/C；daemon 為單一 writer；reader restore；in-process dirty snapshot 語義保留） | S11-S03 |
| ADR-093 | Profile C 端到端＋多節點（memory postgres bridge；capability probe；writer＋reader 節點 runbook；缺服務 fail closed） | S11-S04 |
| ADR-094 | dev profile `FileDocumentSourcePort`（local file／file://／http(s)；size cap；憑證不入 log） | S11-S05 |
| ADR-095 | 媒體/OCR 預設引擎政策（tesseract binary 存在即為預設；capability 回報引擎＋版本；PDF-OCR partial→full 誠實標記） | S11-S06 |
| ADR-096 | HTML ingest（tree-sitter-html；strips scripts/styles；headings/links/tables；source span 至 HTML） | S11-S08 |
| ADR-097 | peers 共享域（own-tenant only（INV-12）；ACL grant；read / read+write；跨租戶禁止；audit trail） | S11-S09 |
| ADR-098 | `memory.import_history` 語意（JSONL/JSON 聊天記錄→session＋episode 映射；provenance；依 import key 冪等；preview 模式） | S11-S10 |
| ADR-099 | JetBrains CI gate 政策（SDK 下載 gated；無 SDK ⇒ `sdk: skipped` 且不宣稱 parity；分發 .zip 宣稱僅在 green runner 存在時成立） | S11-S11 |

## 6. 切片（依 topological order）

### S11-S00 — 基線裁決＋registry 擴張骨架（WS-A，2pd，ADR-089，deps：無）

- **目標**：固定基線（177/29/47/51），裁決 ADR-089..099，預留 op/scope/error/event 位。
- T1：固定 base commit＋registry 快照；完整 gate 跑一次作為基線證據。
- T2：draft ADR-089..099；裁決 op/scope/error/event delta（估算：＋6 ops：`code.graph_status`、`memory.import_history`、`peers.share`、`peers.list`、`peers.revoke`、`peers.status`；＋2 scopes：`peers:read`、`peers:write`；＋2 errors：`LLM_UNREACHABLE`、`GRAPH_RESTORE_INCOMPLETE`；＋5 events：`code.graph.restored`、`memory.history.imported`、`peers.share.granted`、`peers.share.revoked`、`document.source.fetched`）。
- T3：在 registry 註冊本 phase 的 error/scope/event 預留（reservations only，不實作）。
- **Gate G-100**：完整回歸（fmt / check / clippy / test / contract-check）全綠且與基線一致。

### S11-S01 — LLM 自主性：預設 model port 接線（WS-A，12pd，ADR-090，deps：S11-S00）【P0】

- **設計**：domain 保持 model-free（ADR-065）；adapter 在 `ukma-composition`（唯一知道 adapters 的 crate）：`HttpLlmProviderPort`——OpenAI-compatible chat completions，重用現有 `ureq`（無新第三方 dependency、無新 crate）。
- T1：`HttpLlmProviderPort` adapter（chat＋可选 embeddings；超時；錯誤映射）。
- T2：env 配置面（`UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL` / `UKMA_LLM_TIMEOUT_SECS`；僅 env，不寫入 config 檔；README 補充）。
- T3：extraction 接線（env 設定即可用；未設定＝現有 fail closed 路徑不變，`MODEL_UNAVAILABLE`）。
- T4：`consolidation` job port 接線（port wired 即 job 可用；run 觸及 candidate set；未接 ⇒ `CAPABILITY_UNAVAILABLE` 指名缺少的 port）。
- T5：LlmPlanner 接線（fallback 至 HeuristicPlanner 保留；calibrated score floor 不變）。
- T6：model-based compilation arm（明確 flag 開啟；未配置 fallback 決定性）。
- T7：capabilities 回報（`llm: wired|unwired`＋model＋版本；eval 披露塊用）。
- T8：五類測試（configured / no-env / unreachable / timeout / cross-scope）＋e2e（extraction→review→consolidation→search 可查到整合結果）。
- **Gate G-101**：`cargo test -p ukma-integration --test llm_wiring`（＋相關域測試）。

### S11-S02 — 跨 agent 生命週期 hook（MCP fallback 捕捉）（WS-B，10pd，ADR-091，deps：S11-S00）【P0】

- **設計**：hook 支援矩陣（21 個 target 中哪些暴露 native lifecycle callback）；無 native 者以 MCP fallback capture：session pin＋turn-boundary 判定（新 user turn = idle 後首個 user/tool 訊息；assistant 內容自 tool result / assistant 訊息）→ turn_end 等價點 `session.append`（user＋assistant）→ `session.commit`。
- T1：per-target hook 支援矩陣（capability probe；`hooks_supported` 每 target）。
- T2：MCP fallback capture（turn-boundary 規則確定性化；不得遺漏 turn——以錄製 transcript 對照測試）。
- T3：installer 擴展（支援 hook 檔的 target 安裝；idempotent；`capture_mode: native | mcp_fallback | manual` 回報）。
- T4：每 runtime e2e：claude-code（native）、copilot-cli / codex / gemini-cli / opencode（mcp_fallback）→ session.commit→memory extraction 全鏈。
- **Gate G-102**：`cargo test -p ukma-integration --test cross_agent_capture`。

### S11-S03 — 持久共享 code graph（WS-A，14pd，ADR-092，deps：S11-S00）【P1】

- **設計**：`GraphStore` 持久化至 Profile B（SQLite）/ C（Postgres）：nodes/edges 以 `(tenant, project, revision hash)` 為鍵；migration＋`SchemaVersionPort`；daemon 為單一 writer owner（fencing、etag CAS、outbox、kill -9 重放）；reader restore 自 store（無 re-parse）；in-process delta 保留 dirty snapshot 語義（INV-17）。
- T1：GraphStore 持久化 adapter（B/C；nodes/edges 鍵控；migration）。
- T2：reader restore（`ukma init` / `--mcp` / `ukma status` 從 store 恢復完整 graph；無 re-parse）。
- T3：daemon writer 路徑（fencing；etag CAS；outbox；kill -9 重放）。
- T4：`code.graph_status` 操作＋CLI 擴展（persisted revision 數、restored nodes/edges 數、delta）。
- T5：golden fixture：build→kill 進程→新進程 restore（nodes/edges 相同、無 re-parse）＋invalidation（revision 變更→僅 incremental re-parse 變更檔）。
- **Gate G-103**：`cargo test -p ukma-integration --test persistent_graph`。

### S11-S04 — 分佈式／多節點（Profile C 端到端）（WS-C，12pd，ADR-093，deps：S11-S00）【P1】

- **設計**：接線 memory domain 的 postgres 持久化 bridge（M9-S01 fail closed→服務在即可用）；capability probe（postgres+qdrant+neo4j 全在 ⇒ available；任一缺失 ⇒ `CAPABILITY_UNAVAILABLE` 指名服務，INV-06）；多節點 runbook（1 writer（daemon）＋N reader（read-only mode）；fencing；etag CAS；outbox 重放）。
- T1：memory postgres 持久化 bridge 接線。
- T2：Profile C capability probe（三服務全在 ⇒ available；缺失 ⇒ fail closed 指名）。
- T3：多節點 runbook（`docs/deployment/`）：writer＋reader 節點、fencing、read-only reader mode。
- T4：CI 擴展（`profile_c.yml`：3 個 pinned Docker 服務＋parity 套件＋memory bridge 測試；無 Docker ⇒ `services: skipped` 且不宣稱 parity）。
- T5：e2e：節點 A 寫 episode→節點 B 讀取（read_your_writes）；kill A→B 不受影響。
- **Gate G-104**：`tools/profile-c` suite＋memory bridge 測試（本機無服務時以 CI job 為證；本地標 `services: skipped`）。

### S11-S05 — Profile A document source port（dev 端到端 ingest）（WS-B，4pd，ADR-094，deps：S11-S00）【P1】

- **設計**：dev gateway 的 `DocumentSourcePort` 由 `InMemoryDocuments` 換為 `FileDocumentSourcePort`：local file path / `file://` / http(s)（`ureq`）；size cap（`RESOURCE_LIMIT`）；憑證不入 log。
- T1：`FileDocumentSourcePort`（三種來源；size cap；log 衛生）。
- T2：`document.ingest` Profile A 端到端（fetch→parse→index→search）。
- T3：失敗路徑（檔案不存在／404 ⇒ `SOURCE_UNAVAILABLE`；超尺寸 ⇒ `RESOURCE_LIMIT`）。
- T4：五類測試＋e2e（local file＋http fixture server）。
- **Gate G-105**：`cargo test -p ukma-integration --test doc_source`。

### S11-S06 — 媒體/OCR 內建（預設引擎政策）（WS-C，8pd，ADR-095，deps：S11-S00）【P1】

- **設計**：引擎 capability 偵測（tesseract binary 存在 ⇒ `ocr: tesseract-<version>` 回報；不存在 ⇒ 現有 `CAPABILITY_UNAVAILABLE`）；預設引擎政策（binary 存在即選 `ocr-tesseract` 為預設；install script 文件化）；PDF-OCR 路徑（掃描 PDF→OCR 文本層；ADR-048 partial→引擎在時 full；報告引擎＋版本）。
- T1：引擎 capability 偵測＋回報。
- T2：預設引擎政策形式化（`ocr-tesseract` 為預設當 binary 存在；install script 文档）。
- T3：PDF-OCR 路徑（掃描 PDF→文本層；誠實標記 partial/full）。
- T4：媒體 e2e（image→OCR/description→indexed 可搜；audio/video 走 `http-media` port）。
- **Gate G-106**：`cargo test -p ukma-integration --test media_engine`。

### S11-S07 — memory eval 語料入 CI（WS-E，4pd，ADR-087＋授權決策，deps：S11-S01；external：LoCoMo/LongMemEval 授權）【P1】

- T1：授權決策記錄（grant，或改用同等格式之免授權替代語料）——外部。
- T2：CI 切換全語料（ADR-087：license-gated fetch、SHA-pinned、local cache only、永不 vendor，INV-14）。
- T3：judge arm 啟用（經 S11-S01 接線；judge model＋版本入披露）。
- T4：benchmark 報告重跑（`docs/benchmarks/`）＋STATUS 記錄（正式閉合 M9-S16-T8）。
- **Gate G-107**：`scripts/run_memory_eval.ps1`（sample 或 licensed full corpus）＋judge arm（若啟用）＋報告 diff。

### S11-S08 — HTML/網頁 ingest（WS-D，6pd，ADR-096，deps：S11-S00）【P2】

- T1：HTML 抽取（tree-sitter-html（37 語法集內）；strips scripts/styles；headings/links/tables）。
- T2：`document.ingest` 接受 HTML（格式偵測；source span 至 HTML）。
- T3：golden fixture（含 scripts/styles/tables 的網頁）＋negative（JS-only 內容保持 partial，誠實標記）。
- **Gate G-108**：`cargo test -p document-intelligence --test html_golden`。

### S11-S09 — peers／agent 間共享（WS-D，10pd，ADR-097，deps：S11-S00）【P2】

- T1：`peers.share`（own-tenant 內跨 agent 共享 namespace 路徑；read / read+write；ACL grant；audit trail）。
- T2：`peers.list` / `peers.revoke` / `peers.status`（grant 生命週期）。
- T3：共享讀的 ACL filter＋privacy masking（ADR-069 語義；跨租戶 ⇒ FORBIDDEN，INV-12）。
- T4：五類測試＋e2e（A share→B read→B write 被拒（除非 rw）→revoke→B read 被拒）。
- **Gate G-109**：`cargo test -p ukma-integration --test peers`。

### S11-S10 — 歷史匯入（onboarding）（WS-D，6pd，ADR-098，deps：S11-S00）【P2】

- T1：`memory.import_history` 操作（JSONL/JSON 聊天記錄→session＋episode 映射；provenance 記錄；依 import key 冪等；preview 模式）。
- T2：CLI `ukma import <file>`（格式自動偵測：claude-code transcript / generic JSONL）。
- T3：失敗路徑（malformed ⇒ `INVALID_SCHEMA`；重複 import ⇒ 冪等 no-op；超尺寸 ⇒ `RESOURCE_LIMIT`）。
- T4：五類測試＋e2e（import→search 可查到匯入內容→re-import no-op）。
- **Gate G-110**：`cargo test -p ukma-integration --test history_import`。

### S11-S11 — JetBrains 驗收 gate（WS-E，6pd，ADR-099，deps：S11-S00）【P2】

- T1：CI job（Gradle/IntelliJ build；SDK 下載 gated；無 SDK ⇒ `sdk: skipped`，不宣稱 parity）。
- T2：smoke（plugin load；REST client 達 loopback gateway；tool window render）。
- T3：README 誠實邊界更新（分發 .zip 宣稱僅在 green runner 存在時成立）。
- **Gate G-111**：CI job 輸出＋smoke 測試（無 SDK 的 runner 標 `sdk: skipped`）。

### S11-S12 — 合約閉合＋claim 推導（WS-ALL，4pd，ADR-089，deps：S11-S01..S11-S11）

- T1：registry 閉合（最終 op/scope/error/event 數由 S11-S12 adjudicate；估算 183/31/49/56）。
- T2：wire schema 重生＋TS/Go codegen diff gate。
- T3：`coverage_matrix`＋`claim_level` gate。
- T4：`STATUS.md`＋`implementation-status.yaml` Phase 11 附錄＋完整 gate 重跑（一次通過重驗所有 done claim）。
- **Gate G-112**：`cargo run -p ukma-contract-check && cargo run -p ukma-wire-schema -- --check`；**Gate G-113**：`cargo test -p ukma-integration --test claim_level`。

## 7. 缺口 → 切片映射

| 缺口（GAP_ANALYSIS.md） | 優先 | 切片 |
|---|:--:|---|
| 開箱 LLM 自主性 | P0 | S11-S01 |
| 跨 agent 捕捉 | P0 | S11-S02 |
| 持久共享 code graph | P1 | S11-S03 |
| 分佈式／多節點 | P1 | S11-S04 |
| Profile A document ingest 端到端 | P1 | S11-S05 |
| 媒體/OCR 預設引擎 | P1 | S11-S06 |
| eval 語料入 CI | P1 | S11-S07 |
| HTML ingest | P2 | S11-S08 |
| peers／agent 間共享 | P2 | S11-S09 |
| 歷史匯入 onboarding | P2 | S11-S10 |
| JetBrains 驗收 gate | P2 | S11-S11 |
| （非缺口：設計邊界／部署側／non-goals） | — | §3 Non-goals |

## 8. Resume 規則（中斷可續接）

1. **下一個切片** = 依 `deps` 拓撲序、其 deps 全部 `done` 的首個非-done 切片；WS-A..WS-E 相互獨立可並行。
2. **done 驗證**：對任何 claim done 的切片，重跑其 gate 命令；gate 通過 **且** ledger 條目與 evidence 目錄存在，done 才成立（INV-10）。
3. **ledger**：每次狀態變更先寫 `ledger/<slice>.yaml`（decision / changes / tests / license / timestamp / operator），再改 `plan.yaml`。
4. **blocked**：`blocked: await-<adr-id>`——blocking ADR `accepted` 前切片不得開始。
5. **external**：deferred 項（語料授權）追蹤於切片 `external` 欄；切片以 `corpus: sample` 標籤的 fixture 前進，直至外部依賴解決。
6. **冷啟動恢復**：讀 `plan.yaml`（狀態＋deps＋gates）→ `STATUS.md`（named deviations）→ 最近一筆 ledger 條目 → 重跑該切片 gate 確認 → 依 §8.1 選下一切片。

## 9. 收口判準

- 13 切片全 `done`（S11-S00..S11-S12），每切片 gate 通過＋ledger＋evidence 齊備。
- 完整 gate 一次通過：fmt / check / clippy（`-D warnings`）/ 全量 test / `ukma-contract-check`（0 failed）/ wire schema `--check` / `coverage_matrix` / `claim_level`。
- 最終 registry 數由 S11-S12 adjudicate 並記於 `implementation-status.yaml` Phase 11 附錄。
- 所有 named deviations（如 S11-S07 授權未 grant 時的 sample 模式）記錄於 `STATUS.md`。
- 總估算：**98 person-days**（2+12+10+14+12+4+8+4+6+10+6+6+4）。
