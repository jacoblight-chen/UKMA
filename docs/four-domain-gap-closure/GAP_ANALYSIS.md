# 四域缺口分析（agent memory · code · document · knowledge）

> 狀態：proposed（作為 Phase 11 計畫輸入）
> 日期：2026-12-04
> 基線：Phase 10 收口——177 操作 / 29 scope / 47 錯誤碼 / 51 事件；141 suites / 1800 tests / 0 failed；contract-check 13240 / 0 failed
> 方法：capability 級缺口分析；每條 claim 皆綁定證據檔（INV-10：claim 由證據推導，不宣告）
> 證據基：
> - `contracts/api/operation-registry.yaml`（spec 1.4.0，SCHEMA_CLOSED）
> - `README.md`（目前狀態、CodeGraph parity、誠實邊界）
> - `docs/memory-completeness/STATUS.md`（Phase 9，19 切片全 done）
> - `docs/phase10-gap-closure/STATUS.md` 與 `plan.yaml`（Phase 10，15 切片全 done）
> - ADR-038 / 048 / 061 / 063 / 065 / 087 / 088

## 0. 定調：「完整」的邊界

UKMA 是**統一 Intelligence Runtime**：為 agent 提供預建圖譜、索引、檢索與上下文組裝，但 **domain 本身從不调用 LLM（ADR-065）**。因此「完整」分兩層：

1. **作為 agent 的知識／記憶基礎設施**（索引、圖譜、檢索、上下文、記憶生命週期、追溯）→ UKMA 已**非常接近完整**；本文件列出真實缺口。
2. **作為能自我生成／執行／重構的 agent** → 那是 host agent（Claude Code 等）的職責，**不在 UKMA 範圍**（刻意設計，非缺口）。

每條缺口標注性質：
- **真實缺口**：應補足（已對應 Phase 11 切片）
- **設計邊界**：誠實聲明的設計邊界（維持，或需 ADR 決策後才補）
- **部署側**：外部依賴／部署決策（UKMA 提供 port＋適配器；引擎／權重／授權在部署側）

## 1. Code 域（code 34 ＋ pro 29 操作、38 語言）

**已齊備**（證據）：38 語言 tree-sitter 結構抽取（37 語法＋8 偏差語言 pinned，ADR-063）；複雜度／循環依賴／熱路徑／死 import／進入點；symbols／references／callers／callees／dependencies／implementors／importers／相關測試／impact 分析；4 種上下文組裝（`get_ai_context` / `get_edit_context` / `get_curated_context` / `pr_context`）；framework-aware routes（18 spec，`route`/`navigates` 邊級別）；6 合成器（callback / event-emitter / iOS-RN / Expo-Tauri / React re-render / interface-impl，INV-11 誠實層級、completeness partial）；29 Pro 相容操作（10 結構＋19 安全）；watch / invalidate / 增量索引／revision 比較；CLI 旗標＋setup 命令 parity；共享 daemon；21 agent installer。
證據：`README.md` §3／「CodeGraph 對照（parity）」／`docs/phase10-gap-closure/STATUS.md` S10-S01..S02。

| 優先 | 缺口 | 證據 | 性質 |
|:--:|---|---|---|
| P1 | **code index 為 per-process dirty snapshot**（shared daemon 是 warm index 委派，非持久共享圖譜；跨 session 不共享完整 graph） | README「誠實邊界」耐久性條；`dsh-ukma/README.md`（code parse index per-process，僅 parse cache 落盤） | 真實缺口 → S11-S03 |
| P1 | **安全分析為啟發式**（標記候選模式、不證明漏洞；不取代 SAST/DAST/依賴掃描；`--online` OSV transport 失敗 degrade 為 manifest-only） | README「CodeGraph Pro 相容 operations」限制段 | 設計邊界（維持） |
| P2 | **無 build/test 執行整合**（純靜態分析；registry 無執行類操作） | `operation-registry.yaml` 全域掃描 | 設計邊界（屬 agent 職責） |
| P2 | **JetBrains 插件未經驗收 gate**（Gradle/IntelliJ build 未在 gate 執行；不宣稱可分發 .zip） | README「JetBrains 外掛」 | 真實缺口 → S11-S11 |
| P2 | **無 GPU/cuVS 向量搜尋**（明確 CPU-only；`ukma-bench` 明寫 VRAM 未量測） | README「可重現效能量測」；grep 無 GPU/cuVS | 設計邊界（維持） |
| P2 | **ONNX runtime＋權重＋tokenizer 須部署側提供**（不可用時語意通道 degrade 至 static） | README「混合搜尋」 | 部署側 |

## 2. Document 域（document 21 操作）

**已齊備**：Markdown / PDF（文本層）/ DOCX ingest；`parse_preview`／ingest job（`get_ingest_job` / `cancel_ingest_job`）；`extract_relations`；`extract_requirements`（`list_requirements` / `review_requirement`）；`verify_consistency`；`generate_architecture_doc`（代碼事實→架構文件）；`get_source_span` / `list_doc_sources`；`compare_revisions` / `invalidate_revision`；`watch` / `unwatch` / `watch_list`（含 S10-S11 remote watches）；`remove_source`；`describe_media`。
證據：`README.md` §3／`operation-registry.yaml`（document 21）。

| 優先 | 缺口 | 證據 | 性質 |
|:--:|---|---|---|
| P1 | **Profile A 的 document ingest 非端到端**（dev gateway 的 `DocumentSourcePort` 是 `InMemoryDocuments`，不從 `source_uri` 拉取；未預灌 artifact 即 `SOURCE_UNAVAILABLE`；端到端須接 Profile B/C 或測試注入） | README「CodeGraph 對照（parity）」Profile A 註 | 真實缺口 → S11-S05 |
| P1 | **PDF 無 OCR**（ADR-048 明確 partial；掃描件讀不到） | ADR-048；README「誠實邊界」 | 設計邊界＋真實缺口（S11-S06 內建 OCR 引擎政策補足） |
| P1 | **媒體引擎外部化**（`describe_media` 存在，但 OCR／轉錄／VLM 須外部 Tesseract／授權服務；未配置即 `CAPABILITY_UNAVAILABLE`） | `docs/memory-completeness/STATUS.md` M9-S15 | 部署側＋真實缺口（S11-S06 形式化預設引擎政策） |
| P2 | **無 HTML／網頁 ingest**（僅 MD/PDF 文本層/DOCX） | `operation-registry.yaml` document.ingest 格式集 | 真實缺口 → S11-S08 |
| P2 | **無內建 LLM 摘要／翻譯**（皆走 LLM port；未接線即 fail closed） | ADR-065 | 設計邊界（S11-S01 提供預設接線，domain 仍 model-free） |

## 3. Memory 域（memory 45 操作，Phase 9 閉合）

**已齊備**：WM/EM/SM/PM 四層；FSRS 間隔重複＋TTL 衰減＋RL 驅逐；檢索 v2（HNSW＋BM25＋per-kind＋partition-scoped；1M episodes：p95 ~150ms、RSS ~5.7GB）；session 子域（append/get/list/commit/delete＋retention＋archived turn 先寫 durable artifact 再 scrub）；extraction（extract/review_extraction/diff＋7 內建記憶型別）；worker＋durable job queue（7/9 job kinds）；progressive disclosure L0/L1＋`ukma://` namespace（ACL 過濾、有界、防洩漏）；identity/roles/ACL（Principal/Account/User/Role/ApiKey/AclGrant）＋append-only audit trail；privacy＋at-rest 加密（無 key fail closed `ENCRYPTION_UNAVAILABLE`）；pack/backup/cutover（SHA-256、resumable import、BackupScheduler、可回滾）；query planning＋rerank（LlmPlanner＋HeuristicPlanner fallback＋calibrated score floor）；observability；Web Studio＋VS Code memory browser；agent hook 生命週期（session_start/turn_end/session_end/error；3 runtimes；idempotent installer）；skill/rule artifacts（SKILL.md、L0/L1 sidecar、rule grammar）；media ingestion ports；context compilation（wiki/KG/daily report）＋memory eval（LoCoMo＋LongMemEval 適配器、hit@k/MRR/answer_f1）；outbox drain（5 個 `memory.*` 事件端到端）；HTTP 硬化（worker pool、keep-alive、rate limit、TLS）。
證據：`docs/memory-completeness/STATUS.md`（19 切片全 done）。

| 優先 | 缺口 | 證據 | 性質 |
|:--:|---|---|---|
| P0 | **開箱 LLM 自主性**（domain 從不调用 model，ADR-065；`extraction_service_from_env` fail closed `MODEL_UNAVAILABLE`；`consolidation`／`translation_cache_warm` job 須 port 接線；LlmPlanner 退回 heuristic；model 編譯退回決定性） | ADR-065；`docs/memory-completeness/STATUS.md` M9-S04/S05 | 設計邊界（S11-S01 提供預設接線；domain 保持 model-free） |
| P0 | **跨 agent 生命週期 hook 只限 Claude Code**（Copilot/Codex 只拿到 MCP＋`hooks_supported:false`；`turn_end` 自動 append 為 agent 限定） | `docs/memory-completeness/STATUS.md` M9-S13 | 真實缺口 → S11-S02 |
| P1 | **分佈式／多節點**（`postgres` profile fail closed，M9-S01；Profile C 配置驅動、無服務即 fail closed；無一等級叢集模式） | M9-S01；ADR-038；ADR-061 | 真實缺口 → S11-S04 |
| P1 | **發布版 memory eval 語料未入 CI**（M9-S16-T8 deferred：授權；S10-S13 已建 license-gated fetch＋sample 執行，全語料待授權） | M9-S16-T8；ADR-087；`docs/phase10-gap-closure/STATUS.md` S10-S13 | 真實缺口（外部：授權）→ S11-S07 |
| P2 | **Agent 歷史匯入 onboarding**（有 `pack_import`（resumable）＋document ingest，無明確「匯入既有聊天歷史」流程） | `operation-registry.yaml` | 真實缺口 → S11-S10 |
| P2 | **Agent 間共享（peers）／公開共享** | grep 確認 UKMA 無 peers、無 sharing/public access | 真實缺口 → S11-S09 |

## 4. Knowledge 域（compilation＋traceability 13 操作）

**已齊備**：compilation（wiki/KG/daily report；model-based 須明確 flag、fallback 決定性）；traceability 全鏈狀態機（Requirement→Component→Symbol→TestCase→Evidence；結果帶來源版本＋可信度）；`extract_relations` / `extract_requirements`；Neo4j adapter（Profile C）；36 個封閉 payload schema＋事件（`document.ingest.accepted` / `code.revision.stale` 等）。
證據：`README.md` §3／`docs/memory-completeness/STATUS.md` M9-S16／`operation-registry.yaml`（traceability 13）。

| 優先 | 缺口 | 證據 | 性質 |
|:--:|---|---|---|
| P1 | **KG 為編譯產物，非維護式互動圖譜**（無一等級圖譜維護／策展操作；Neo4j 僅 Profile C） | M9-S16；ADR-087 | 設計邊界（S11-S04 Profile C 端到端＋S11-S09 共享部分補足） |
| P2 | **知識衝突偵測僅 `verify_consistency`**（無跨域矛盾／衝突自動偵測） | `operation-registry.yaml` | 真實缺口（外延；本 phase 觀測、不獨立切片） |
| P2 | **無跨域統一推理查詢**（context ops 已跨域組裝，但無「code+doc+memory+knowledge 一次融合答案」） | `README.md` context ops | 部分缺口（S11-S02/S03 改善上下文組裝；不獨立切片） |

## 5. 跨域／系統級

| 優先 | 缺口 | 證據 | 對應 |
|:--:|---|---|---|
| P0 | **LLM 自主性邊界**（貫穿四域；所有 LLM 依賴功能須外部 model port 接線） | ADR-065 | S11-S01 |
| P1 | **分佈式／多節點** | M9-S01；ADR-038/061 | S11-S04 |
| P1 | **Dev profile（A）非端到端**（`JsonFileAdapter` 僅開發、無跨進程耐久性；document source in-memory；code index per-process） | README「誠實邊界」 | S11-S03 / S11-S05 |
| P1 | **GPU/cuVS** | 設計邊界 | 維持（non-goal） |
| P2 | **無 managed/SaaS 商業版**（100% 本地；hosting 產物 self-hosted only，不宣稱經營 hosted SaaS） | ADR-088；S10-S10 | non-goal |

## 6. Non-goals（本 phase 明確不做，含理由）

1. **Managed / hosted SaaS**——hosting 產物（Dockerfile＋compose＋runbook，S10-S10）self-hosted only；經營 hosted 服務是產品決策，非代碼缺口（ADR-088）。
2. **GPU / cuVS 向量搜尋**——CPU-only 為明確設計；`ukma-bench` 明寫 VRAM 未量測。
3. **SAST / DAST**——安全分析為啟發式候選模式偵測（誠實聲明）；不取代 SAST/DAST/依賴掃描。
4. **Build / test 執行**——UKMA 是 intelligence runtime；執行屬 host agent 職責。
5. **ONNX runtime / 權重 / tokenizer 打包**——部署側提供；不可用時 degrade 至 static（誠實 degrade，非靜默）。
6. **新增第三方 dependency 或 crate**——SBOM 以 Ed25519 簽章固定（私鑰不在庫）；新 adapter 一律重用 workspace 內現有 crate（如 `ureq`）。

## 7. 總結與優先序

| 優先 | 主題 | 切片 |
|:--:|---|---|
| P0 | LLM 自主性（開箱接線，domain 保持 model-free） | S11-S01 |
| P0 | 跨 agent 記憶捕捉（hook＋MCP fallback） | S11-S02 |
| P1 | 持久共享 code graph | S11-S03 |
| P1 | 分佈式／多節點（Profile C 端到端） | S11-S04 |
| P1 | Profile A document ingest 端到端 | S11-S05 |
| P1 | 媒體／OCR 預設引擎政策 | S11-S06 |
| P1 | memory eval 語料入 CI（外部：授權） | S11-S07 |
| P2 | HTML ingest | S11-S08 |
| P2 | peers／agent 間共享 | S11-S09 |
| P2 | 歷史匯入 onboarding | S11-S10 |
| P2 | JetBrains 驗收 gate | S11-S11 |
| — | 合約閉合＋claim 推導 | S11-S12 |

**一句話**：UKMA 已是「架構完整的四域知識 runtime」；要成為「開箱即用、跨 agent、可規模化的完整 agent 系統」，需補上 **LLM 自主性、跨 agent 捕捉、持久共享圖譜、分佈式規模化** 四塊，加上媒體/OCR 預設引擎與官方語料入 CI；其餘為設計邊界或部署側決定。
