# UKMA 知識管理統一方針（KNOWLEDGE-UNIFICATION）

> **狀態**：提案（DRAFT v2）——待 ADR 審查後進入 contract-first 流程
> **日期**：2026-12-13（v2：全量源碼盤點後更新，2026-12-12 為 v1）
> **上游**：`docs/UKMA_v0.2.0_Full_Spec.md`（權威規格）、`docs/migration/ledger/`（**缺失**，見 P0）
> **範圍**：整合 codegraph（TS）、codegraph-ai（Rust）、OpenViking 的功能至 UKMA，合併所有相似功能，建立完整的知識管理系統架構
> **v2 變更**：① 新增 **Traceability Engine** 完整對照與整合決策（v1 完全未涵蓋）；② 三上游全量源碼盤點（MCP 工具逐一核對、常量逐一驗證），修正 5 處 v1 失實數字（§1 標 ⚠️）；③ 補入 ~20 項 v1 漏列的可移植功能（雙引擎 parity gate、WAL valve、git mining、prompt-injection guard、dynamic-boundary 報告、pr_context 變更分類、merge 安全政策、bootstrap 注入集、exact-identity recall 等）；④ 新增 10 條「單一實作」整合不變量（§2）與 6 條新合併決策（§4.9–4.14）；⑤ 新增 ADR-INT-011…014。

---

## 0. 摘要（TL;DR）

UKMA 已是「統一 Knowledge & Memory Runtime」：244 操作（SCHEMA_CLOSED，domain 分佈 code 36 / doc 26 / memory 53 / namespace 10 / live 10 / peers 4 / gateway 18 / traceability 13 / system 40 / pro 29 / oauth 5）、68 註冊事件（v1 誤記 51 ⚠️）、53 封閉錯誤碼、六 port 可替換儲存、`ukma://` namespace、Fractal Memory 四層（WM/EM/SM/PM）＋FSRS＋九階段 consolidation、Traceability 六 kind link 狀態機＋三維有效性（§40.3）、對 OpenViking 的 C1–C4 clean-room port、VikingBot 編譯 deterministic 層。

**本提案不是綠地重建**，而是四件事：

1. **治理修復**：`docs/migration/ledger/` 在本 workspace 缺失、MIG-01 gate 仍 FAIL；另發現 **traceability 治理缺口**——spec §36.2 要求的 `trace.link.stale` 事件未進封閉 event registry，且 `traceability-engine` 參考實作**未發出** 5 個已註冊 trace 事件（crate 內無 outbox）。P0/P1 一併修復。
2. **能力補齊**（確認缺口，grep＋源碼驗證，非推測）：
   - **Traceability 未接線**：code→memory 零連結（codegraph-ai CodeLink 對等缺失）、code→document 零 producer、`DerivedFrom` 有 enum 無記錄型（§3.10）
   - CodeLink＋auto-invalidation（codegraph-ai 獨有；其 `MemoryReviewSuggestion`/`SuggestedAction`/`CodeChangeType` 已定義**但未接線**，invalidation 單向無 re-activate——UKMA 的 revalidation 佇列（TAPI-12）比上游更強，port 方向是上游的 review suggestion 進 UKMA 佇列，而非反之）
   - bi-temporal 記憶元資料（AI `TemporalMetadata` 雙時間軸＋provenance 欄位）
   - SemanticProcessor：`.abstract.md`/`.overview.md` L0/L1 sidecar 生成（OpenViking 獨有；v2 補全 8 項觸發事件＋freshness 政策＋exact 常量，§3.4）
   - framework synthesizer 擴充（UKMA 僅 tauri/expo-router 2 個 vs codegraph(TS) **38 個 resolver＋51 個 synth pass** ⚠️ v1 記「30+」）＋ SFC 模板語言
   - skill domain（TC2-skills 未 port）
   - LLM intent planner（OV `IntentAnalyzer`：max 5 訊息＋30k 摘要→typed queries；**代碼上界 3 個 planned queries** ⚠️ v1 僅記「0–5」）
   - gateway recall/replay/save/compaction（OV 循環**本身即 streaming（SSE relay）**；UKMA gateway v1 非 streaming；v2 補 Recall 門檻 budget≥64／query≥3、compaction window 1M／threshold 0.9、4k 注入預算**不含 SOUL**）
   - agent log ingestion（OpenViking **8** 個 adapter ⚠️ v1 記 6：claude_code/codex/cursor/hermes/mimo/openclaw/opencode/workbuddy，兩種 cursor 基座）
   - **git mining**（AI 獨有 3 工具＋10 個歷史/相似度 pro 工具，v1 漏列）
3. **相似功能合併**：每項重複能力指定「單一實作勝出」（§4），並以 **10 條整合不變量（U1–U10，§2）** 結構化——所有 port 落進既有 crate 的既有邊界，不建立平行 subsystem。
4. **Traceability 升為跨域連結唯一權限**（spec §20.2 已指定，本提案落實）：CodeLink、verify_design/design_gaps、memory_diff、experience_lineage、MediaProvenance 全部收斂到 6 個 `TraceKind`＋`ValidityVector`，不新增平行 link 型（§4.9–4.14）。

**關鍵既有決策（本提案不推翻，僅重新宣告）**：
- **D4**：UKMA 保留 `ukma://`、拒絕 foreign scheme（golden test 斷言 `viking://memory/x` → `INVALID_ARGUMENT`）。OpenViking 的 URI *語義*（scope、`~` alias、path 變數、ACL）port 進 `ukma://`，scheme 不改。
- **AGPL 邊界**：C-a（clean-room re-implementation）預設、C-b（feature-gated 選項）非預設、C-c（代碼合併）禁止。本提案所有 port 皆 C-a。
- **SCHEMA_CLOSED**：新增操作必須先走 contract（registry + scope + error + event + wire schema）＋ ADR。
- **§40.3 三維有效性**：historical validity / current applicability / index freshness 三維獨立；`stale` 僅是 workflow 狀態，不可同時代表「歷史失效」或「索引落後」。

**規模**：14 個新 ADR（ADR-INT-001…014）、P0–P7 八個 phase、約 45–55 個新增/擴充操作（詳見 §6）＋2 個新事件（`trace.link.stale`、`memory.derivation.recorded`）＋1 個新記錄型（`DerivationProvenance`）。

---

## 1. 現況盤點（2026-12-12 調查事實）

| 專案 | 形態 | 核心（v2 源碼核對） | 儲存 |
|---|---|---|---|
| **codegraph**（TS） | 本地優先 CLI（24 verbs）＋MCP（8 tools，預設 surface＝explore only）＋Rust kernel/WASM 雙引擎（30 語言 parity gate） | 41 語言抽取、**38 framework resolvers＋51 synth pass** ⚠️（v1 記「30+」）、shared daemon（O_EXCL lock、refcount、5min idle／30min 背書）、三級 adaptive watcher（≤2 檔 300ms／2000ms 窗／>500 檔 full scan-diff）、WAL valve、explore 預算階梯表 | 專案內 `.codegraph/codegraph.db`（SQLite＋FTS5＋WAL），**無向量** |
| **codegraph-ai**（Rust） | 單一 binary：MCP（42 tools，count 有 test 固定）＋27 pro（17 security＋10 分析）＋LSP＋`--watch`＋`--serve`＋`--run-tool` | 38 語言 tree-sitter、memory layer（5 MemoryKind、bi-temporal `TemporalMetadata` 雙時間軸、CodeLink 8 節點型、auto-invalidation 4 觸發點）、embedding 全鏈（bge-small 384d/512tok、jina-code-v2 768d/8192tok、granite-97m 384d/32768tok、static model2vec 256d ~100×）＋**embed-text stamping**（schema=3）、docs store（heading-tree leaf chunk＋**prompt-injection guard**）、`pr_context`（4 段 git diff＋變更分類）、`git_mining`（3 工具）、`--profile` surface filter | 全域 `~/.codegraph/`（RocksDB＋HNSW） |
| **OpenViking** | Python server＋Rust CLI/RAGFS（AGFS 的 Rust 重實作，plugin：memfs/kvfs/localfs/queuefs/s3fs/serverinfofs/sqlfs）＋VikingBot＋gateway（**streaming SSE relay**） | `viking://` 虛擬 FS（6 scope＋bitmask ACL）、L0/L1/L2 分層（SemanticProcessor：8 觸發事件＋freshness 政策＋sample_limit 32）、find（min_score 0.35）/search（IntentAnalyzer：5 訊息＋30k 摘要，planned queries **代碼上界 3**）、session→memory（**8 個 ingest adapter** ⚠️、兩階段 commit、memory_diff.json 審計、auto-commit 政策）、`ov compile`（Map→Shuffle→Reduce→Finalize，skill 驅動）、MCP tool registry（revision 哈希＋server 端憑證解析）、skill 生命週期、**merge 安全政策** | AGFS 內容＋vector index 雙層（md5(account:uri) 檔案 id） |
| **UKMA**（目標） | 單一 Rust binary＋4 surface＋5 host | 244 操作：code 36 / doc 26 / memory 53 / namespace 10 / live 10 / peers 4 / gateway 18 / traceability 13 / system 40 / pro 29 / oauth 5；**68 註冊事件** ⚠️（v1 記 51，實測 68，README/spec 三處不一致已記錄）；53 封閉錯誤碼；`ukma://` namespace＋WebDAV；C1–C4 clean-room port；Fractal Memory 四層＋FSRS＋九階段 consolidation；**Traceability 13 操作＋6 kind＋三維有效性** | 六 port＋6 adapter（embedded/sqlite/postgres/qdrant/neo4j/filesystem） |

**UKMA 已有（整合時直接依賴）**：
- 契約層完整（registry 15 欄位、53 封閉錯誤碼、**68 註冊事件**、port-parity `verified=true`）
- retrieval-engine（RRF 融合、PPR 圖近鄰排序、HNSW ANN、五策略規劃器）——已涵蓋 codegraph-ai 的 BM25＋semantic＋graph-proximity 混合檢索的算法核心
- C3 port：`code-intelligence/src/retrieval.rs`（含 `IntentExpander` best-effort 鉗位）
- C4 port：`code-intelligence/src/compile.rs`（VikingBot compile deterministic 層：OKF frontmatter、hash-conditional 寫、wiki page 形狀）
- `memory-extraction/src/chat_agent.rs`＝`ov chat` 對等
- session 管理（不可變 turns、commit→archive、tombstone＋receipt）＋`ukma-hooks`（5 lifecycle 點）
- shared daemon、WebDAV surface、web-studio、Go/Python/TS SDK（registry codegen）

**確認缺口**（grep 驗證，非推測；v2 補第 6–9 項）：
1. `CodeLink`／code-link／CodeLink：**0 匹配**——memory 與 code graph 的連結＋auto-invalidation 完全不存在（全 crate grep `codelink|bitemporal|git_mining` 均 0 匹配）
2. `.abstract.md`/`.overview.md` 生成：memory-extraction 僅 `abstract_line` 讀取使用，**無 SemanticProcessor 生成管道**
3. framework synthesizer：`synthesis/tb2.rs` 僅 tauri/expo-router（B2 port），**缺 codegraph(TS) 38 resolver 其餘 36 個＋51 synth pass 其餘 ~49 個＋SFC 模板語言**（v1 記「~28」⚠️）
4. `IntentExpander` 是鉗位（caller 提供），**無內建 LLM query planner 實作**
5. `docs/migration/ledger/` 缺失、MIG-01 FAIL——任何「移植狀態」宣稱目前只能靠 `tristream.rs` ported list（B2 18/19、C2 4/6）＋gate 測試
6. **traceability 未接線**：`traceability-engine` 參考實作為 in-memory `BTreeMap`、**未 emit 5 個已註冊 trace 事件**（crate 內 0 處 outbox）；`trace.link.stale` 在 spec §36.2 必要清單但封閉 event registry **無此條目**；code→memory 零連結型、code→document 零 producer；`TraceKind::DerivedFrom` 有 enum **無任何 derivation 記錄型**（`lineage` 字串全 crate 0 匹配）
7. **git mining 缺失**：AI 的 `mine_git_history`/`search_git_history`/`mine_git_history_for_file` 無對等
8. **docs 攝取無 prompt-injection guard**：AI docs store 有 `INJECTION_NEEDLES` 偵測，UKMA document-intelligence 無對等
9. **watcher 缺三級 debounce＋HEAD 監控**：UKMA indexing-engine 無 TS 的 scoped fast path／full scan-diff 自癒、無 AI 的 `.git/HEAD` BranchWatcher

---

## 2. 合併原則

1. **UKMA 是唯一的 knowledge runtime**：三個上游保留為 *parity oracle*（pin SHA＋golden fixtures），不再是平行產品。
2. **契約優先**：任何新操作先進 `contracts/api/operation-registry.yaml`（含 15 欄位）＋ wire schema，`ukma-contract-check` 通過才算完成；scope 依 deny-by-default 註冊。
3. **D4 不變**：`ukma://` 保留；foreign scheme 繼續被拒（golden test 不改）；OpenViking URI 語義以「映射表」port（§3.4）。
4. **AGPL 邊界不變**：C-a 預設（clean-room，引用上游行為不引用代碼）、C-b feature-gated 非預設、C-c 禁止。
5. **每項重複能力 = 單一實作**（§4 勝出表），上游差異以 profile/flag 表達，不 fork 邏輯。
6. **誠實邊界**：port 時保留 INV-11（synthesized edge 永不 `static_exact`）、capability gap 報告（不靜默降級）、model stamping（向量記錄 model＋settings）。
7. **parity 證據**：每個 port 的 slice 進 `tristream.rs` ported list＋golden fixture＋ledger yaml（補回 ledger 格式，spec §4）。
8. **§40.3 三維有效性**：historical validity / current applicability / index freshness 三維獨立；`stale` 僅是 workflow 狀態，禁止用同一個 `stale` 同時代表「歷史失效」與「索引落後」。
9. **審計經事件**：一切跨域變更經封閉 event registry＋outbox（§36.2）；domain 不得私設平行審計結構。

### 2.1 整合不變量（U1–U10，v2 新增）

「最架化」的結構化表述——十條不變量，每個 port 完成時必須可驗證（golden test 斷言）：

| # | 不變量 | 內容 | 被整合的上游 |
|---|---|---|---|
| **U1** | **單一 link 權限** | 所有跨域關係（code↔doc、code↔memory、session→memory、doc↔doc derivation）一律走 Traceability 的 6 個 `TraceKind`＋`TraceLink`；任何 domain 不新增平行 link 型。U1 是 §20.2「Traceability 為跨域關係唯一寫權限」的落實 | AI CodeLink、OV experience_lineage、verify_design/design_gaps 判定 |
| **U2** | **單一有效性模型** | 全部時效性元資料可折入 `ValidityVector` 三維；`stale` 僅 workflow 狀態 | AI bi-temporal `TemporalMetadata`（valid time＋transaction time＋provenance）、OV freshness 元資料 |
| **U3** | **單一審計源** | memory_diff、session commit、consolidation、trace revalidation 一律經 event registry＋outbox；`compare_revisions`（TAPI-10）＝審計快照的檢視 | OV memory_diff.json、session archive |
| **U4** | **單一 watcher** | 檔案事件＋HEAD 變動＋git hook 三源汇入 indexing-engine 一個 watcher；三級 debounce（scoped fast path≤2 檔 300ms／burst 窗 2000ms／>500 檔 full scan-diff 自癒）＋backoff ×2 上限 30s | TS adaptive watcher＋git hooks（post-commit/merge/checkout）、AI BranchWatcher（.git/HEAD 2s debounce——interactive rebase 重複寫 HEAD） |
| **U5** | **單一抽取 gate** | 抽取引擎能力協商＋per-file 透明 fallback＋grammar 版本 parity gate（CI 強制，`CODEGRAPH_KERNEL_EXPECT` 對等）；動態邊界**誠實報告**（不偽裝 `static_exact`） | TS kernel/WASM 雙引擎＋30 語言 parity 測試＋dynamic-boundary 報告＋defer/timeout memo |
| **U6** | **單一不可信輸入 gate** | 不可信文本（docs 攝取、MCP 回應、skill 內容）過同一 injection/路徑/權限 gate；path refusal 與 `require_read_only` 是其兩面 | AI `INJECTION_NEEDLES`（「ignore previous instructions」等）、TS `PathRefusalError`（isError 僅此一类）、OV MCP 憑證 header 解析 |
| **U7** | **單一儲存硬化** | checkpoint valve：soft/hard 雙閾＋writer backpressure＋fail-closed abort＋at-rest trim；落進 storage adapter 層 | TS WAL valve（256MB soft／2× hard／64MB trim；measured 45s vs 19+ min） |
| **U8** | **單一 derivation 記錄** | `DerivationProvenance` 記錄型（inputs、method、confidence、producer、source_hash、target_hash、produced_at）是**唯一**派生記錄；`TraceKind::DerivedFrom` 的物化；既有 `MediaProvenance`（ADR-073）與 `ImportProvenance`（ADR-098）收斂為其特例 | OV experience_lineage（experience↔trajectory tag）、PortSlice（build-time） |
| **U9** | **merge 安全政策** | 合併僅同 identity；過大／混合則 split；compact 僅重複措辭；**永不 drop／weaken／generalize 事實**——化為 consolidation/merge gate 的 assertable invariants（上游僅自然語言政策） | OV merge 安全政策 |
| **U10** | **雙 recall 政策** | recall 兩態：`exact_identity`（task_signature 精確匹配、**無 fallback**）與 `relevance`（相似度＋門檻）；policy flag 由 caller 宣示，禁止隱含混合 | tau2 精確身份召回（VikingBot recall 僅 exact task 匹配）、OV 相似度召回 |

---

## 3. 能力對照矩陣

狀態碼：✅ 已覆蓋（需 parity 驗證）｜🔶 部分覆蓋｜❌ 缺口（port 計劃見 §6）｜🚫 不採用（有理由）

### 3.1 Code Intelligence

| 能力 | TS | AI | OV | UKMA | 決定 |
|---|---|---|---|---|---|
| 符號搜尋（BM25＋semantic） | ✅ FTS | ✅ | — | ✅ retrieval-engine | **採用 UKMA**；embedding profile 擴充 |
| callers / callees / call graph / traverse | ✅ | ✅ | — | ✅ code domain | 採用 UKMA |
| impact / blast radius | ✅ 同專案 | ✅ **跨專案** | — | 🔶 本專案 | **補跨專案維度**（經 C6 federation） |
| context 組裝（intent-aware＋budget） | explore | 3 tools | — | ✅ 3 tools＋context-engine | 採用 UKMA；**加 explore Read-equivalent 變體**（逐字 source＋行號＋輸出預算＋session 去重） |
| affected（import→測試檔，CI） | ✅ `--cross-tier` | ✅ find_related_tests | — | 🔶 | **port `--cross-tier`**（client HTTP→server route 跨進程追蹤） |
| 循環依賴 | ✅ | ✅ | — | ✅ | 採用 UKMA |
| 檔案樹 / 索引狀態 | ✅ files/status | ✅ module_summary | — | ✅ | 採用 UKMA |
| 38/41 語言抽取 | ✅ kernel＋WASM | ✅ 37 crate | — | ✅ 38 語言 registry（37＋8 pinned 偏差，ADR-063） | 採用 UKMA；**補 SFC 模板語言**（vue/svelte/astro/razor/liquid/cfml/dfm/mybatis） |
| framework synthesizers | ✅ **38 resolvers＋51 synth pass**（tierEdges、tauriEdges、testRequestEdges、mybatisEdges、cFnPtrEdges 為 batched kernel sweep；成本排序 `SYNTH_PASS_COST_HINT`）⚠️ v1 記「30+」 | — | — | 🔶 **2 個**（tauri/expo-router） | **port 剩餘 36 resolvers＋~49 passes**（react-router、next、sveltekit、goframe、angular、vue-router、tanstack、go-stdlib、shopify-themes…）——最大單項工作量；INV-11 級別標籤（`SynthesisLevel`）維持 |
| shared daemon（多 client 共享、refcount、idle 退出、多專案 LRU） | ✅ O_EXCL lock、writer 交接＋challenge/identity 證明、PPID watchdog、5min idle／30min 背書、**多專案 LRU（8 專案、10min 閒置）**、read-only fallback engine | 🔶 `--serve` | — | ✅ 有 shared daemon | 採用 UKMA；**port**：三級 adaptive debounce（U4）＋worktree mismatch 偵測＋git hooks 選裝＋**多專案 LRU cache**＋lock 硬化（O_EXCL＋handover） |
| branch 切換差分重索引 | 🔶 **TS 無 BranchWatcher**——branch 切換＝`post-checkout` git hook＋worktree mismatch 偵測＋>500 事件風暴吸收（v2 校正：v1 暗示 TS 有） | ✅ BranchWatcher（monitor worktree 解析後 `.git/HEAD`，2s debounce——**長於**檔案 watcher 300ms，因 interactive rebase 重複寫 HEAD） | — | ❌ | **port 為單一 watcher 的第三源**（U4）：TS git hooks（post-commit/merge/checkout）＋AI HEAD watcher（2s）＋檔案 watcher 三級 debounce，統一在 indexing-engine |
| 複雜度分析 | — | ✅ | — | 🔶 | **補新操作** |
| hot paths / dead imports / find-by-signature / find-by-imports / entry points / pattern search / error search | — | ✅ | — | ❌ | **補新操作**（7 項） |
| `graph-only`（跳過 embedding） | — | ✅ flag | — | 🔶 | **確認 CLI flag；缺則補**（embedding-engine capability 協商已有基礎） |
| `--run-tool` one-shot（CI/腳本） | — | ✅ | — | 🔶 ukma-cli | **確認；缺則補** |
| Pro 安全分析（27 tools：SBOM/OWASP 類/IaC/secrets/SARIF…） | — | ✅ pro | — | ✅ pro 29 | **parity 驗證**（UKMA pro 29 ⊇ 對應項；缺項補） |
| kernel↔wasm 雙引擎＋語法一致性 parity gate | ✅ 獨有：per-language 路由＋`verifyContract`（byte-equal NodeKind/EdgeKind 表）；**所有失敗模式→wasm fallback**（defer/timeout memo、error-tree 政策、UTF-16 重解析） | — | — | — | **port gate 概念**（U5）：抽取引擎 capability 協商＋per-file 透明回退＋**grammar 版本 parity gate**（CI 強制：pin grammar 版本＋節點型表一致性斷言）；動態邊界誠實報告（見下） |
| WAL valve（checkpoint 背壓硬化） | ✅ 獨有：256MB soft／2× hard 背壓／fail-closed abort／64MB at-rest trim（measured 45s vs 19+ min） | — | — | 🔶 sqlite adapter | **port 至 storage adapter 層**（U7）：checkpoint soft/hard 閾＋backpressure＋fail-closed abort＋at-rest trim |
| worker 回收＋parse 預算 | ✅ 獨有：每 250 檔回收 worker（WASM 線性記憶體只增）、per-file parse timeout＋預算、協作 yield | — | — | 🔶 | **port**（索引管道 worker 池回收策略） |
| dynamic-boundary 報告 | ✅ 獨有：誠實列出「此 dispatch 無法收斂」的邊界＋per-synthesizer 領土註解 | — | — | 🔶 INV-11 級別（靜默） | **port**（合成層加「未收斂邊界報告」操作；與 INV-11 互補：級別標籤回答「這是合成的」，本報告回答「哪些是有意不做的」） |
| dead code / type hierarchy / parameter flow | ✅ 獨有：`graph/dead-code.ts`、`implementations` CLI（MAX_DESCENDANTS）、parameter-flow planning（型別跨呼叫流）＋synthesis_inputs 持久化 | 🔶 find_by_signature（模式匹配） | — | ❌ | **port**（3 個新操作：`code.dead_code`、`code.find_implementors`（型別階層）、`code.parameter_flow`） |
| edge 唯一身分索引 / unresolved_refs 生命週期 | ✅ 獨有：(source,target,kind,line,col) 唯一——兩遍不會 mint 重複 edge；unresolved_refs pending→resolved/failed 生命週期＋name_tail 重試 | — | — | 🔶 抽取引擎 | **port**（抽取引擎 edge 去重索引＋unresolved 引用生命週期狀態） |
| git mining（commit 歷史挖掘） | — | ✅ **獨有**：`mine_git_history`（全倉）、`mine_git_history_for_file`（單檔）、`search_git_history`（查詢）＋10 個 pro 工具（coupling/duplication/similarity/cluster/compare/cross-project） | — | ❌ | **port 至 memory domain**（commit 歷史→SM/EM 萃取管道：作者/訊息/變更範圍→episodic＋semantic 候選）＋code 查詢檢視（U1 下經 Traceability 記錄 session→memory 來源） |
| 索引新鮮度機制（index-version warning、answer-freshness 驗證、catch-up gate） | ✅ 獨有：index-version 一次性警告、答案新鮮度驗證、catch-up gate（落後時拒絕答新問題） | — | — | 🔶 有 revision 概念 | **port**（索引版本警告＋答案附 `index_generation`/`staleness`——與 §20.2 讀取契約同形） |
| success-shaped 錯誤整形 | ✅ 獨有：NotIndexed/WSL 等→guidance 回應（**非 isError**）；`isError` 僅 `PathRefusalError` | — | — | 🔶 封閉錯誤碼 | **port 至 MCP surface**（能力缺失→guidance 非錯誤；路徑拒決→命名拒決） |
| 瀏覽器 viewer / prompt-hook / 自升級 | ✅ 獨有：viewer 環回 :4747 發行剔除；**prompt-hook 三級 gate**（HIGH＝index 驗證過的結構關鍵詞→full explore 注入；MEDIUM＝prose 詞匹配符號名片段→短清單；否則靜默；**所有失敗路徑 exit 0**，永不破用戶 prompt）；自升級 bundle/npm/npx/source | — | — | 🔶 web-studio | viewer 歸 web-studio；**prompt-hook 歸 ukma-hooks**（加 `PrePrompt` 事件映射＋三級 gate＋exit-0 安全契約）；自升級 🚫（與單二進位發行策略衝突） |

### 3.2 Document Intelligence

| 能力 | AI | UKMA | 決定 |
|---|---|---|---|
| MD / PDF（文本層）/ DOCX 攝取＋watch | ✅ md only | ✅ 26 操作 | 採用 UKMA |
| 文件搜尋 / 來源版本 / revision 比較 | ✅ | ✅ | 採用 UKMA |
| extract_relations / verify_consistency / extract_requirements / review_requirement | ✅ verify_design | ✅ | 採用 UKMA |
| doc↔code 交叉驗證（forward/reverse/both） | ✅ verify_design | 🔶 verify_consistency（doc 內一致性） | **補 code 維度**（doc 識別子→graph 節點解析） |
| **design_gaps**（doc 有、code 無的識別子） | ✅ | ❌ | **port 新操作** |
| generate_architecture_doc | ✅ 圖自動產 | 🔶 純渲染器（facts port 注入） | **接線 ArchitectureFactsPort ← code graph 事實**（port 未接線時維持 `ModelUnavailable` 拒絕，不靜默降級） |
| heading-tree chunk＋embedding 持久化 | ✅ | 🔶 doc ingest 有 chunking | **確認 chunk 是否進向量；缺則補** |
| PDF OCR | —（誠實邊界） | —（誠實邊界） | 🚫 維持不採用（兩邊都沒有） |

### 3.3 Memory

| 能力 | AI memory layer | OV session/memory | UKMA | 決定 |
|---|---|---|---|---|
| 記憶分層 | 5 MemoryKind | memories/（profile/preferences/entities/events/cases/trajectories/experiences） | ✅ WM/EM/SM/PM 四層 | **採用 Fractal Memory**；5 Kind→SM/EM/PM 映射表（§4.4） |
| **bi-temporal**（知識何時為真 vs 何時被記錄） | ✅ `TemporalMetadata`（Graphiti 啟發）：valid time（`valid_at`/`invalid_at`）＋transaction time（`created_at`/`superseded_at`）＋provenance（`commit_hash`/`version_tag`）；點查詢 `was_valid_at(t)`/`was_current_at(t)` | 🔶 freshness metadata | ❌ | **port 為 `ValidityVector` 對齊的欄位**（U2）：valid time→`CurrentApplicability`＋asserted revision；transaction time→link 時間戳＋revision 鏈；**不進 FSRS 輸入** |
| **CodeLink＋auto-invalidation**（memory 連結 code 節點、code 變動 flag memory） | ✅ `CodeLink { node_id, node_type（8 種：Function/Class/Module/File/Variable/Import/Interface/Trait）, relevance 0–1 預設 1.0, line_range }`；auto-invalidation 4 觸發點（watcher 檔案 modify 重解析前收集 node ID、檔案 remove、graph 節點移除、branch switch）；**flag 非 tombstone**（`invalid_at=Some(now)`，排除於 current 查詢但仍可檢索）；**單向**——無 re-activate 操作；`MemoryReviewSuggestion`/`SuggestedAction`/`CodeChangeType`（Deleted→Invalidate/1.0、SignatureChanged→Review/0.9）**已定義但 0 呼叫點（未接線）** | — | ❌ | **port 方向校正（v2）**：CodeLink 不進 memory-domain 平行型，而是 **`TraceKind::Implements`/`References`＋Code endpoint 的 `TraceLink` 投影**（U1）；auto-invalidation 映射 `observe_endpoint`（head 移動→`Stale`）＋**新 `trace.link.stale` 事件**＋memory 域 review flag；AI 未接線的 review suggestion 型→UKMA **revalidation 佇列（TAPI-12）的 policy 輸入**（UKMA 比上游多一個 restore 半邊） |
| hybrid 搜尋（BM25＋semantic＋graph proximity） | ✅ 0.3/0.5/0.2 | ✅ | ✅ RRF＋PPR＋HNSW | 採用 UKMA |
| agent 來源標記 | ✅ agentSource | — | ✅ agent fractal 隔離 | 採用 UKMA |
| session commit 兩階段（同步 archive＋背景萃取） | — | ✅ | 🔶 commit→archive 已有；萃取在 memory-extraction | **對齊兩階段語義**（Phase 1 回 task id；Phase 2 背景：摘要＋萃取＋diff 審計） |
| **memory_diff.json 審計**（adds/updates/deletes＋skipped＋reason） | — | ✅ | 🔶 consolidation 有 review 階段 | **補 diff 審計事件**（進 event registry，含 before/after） |
| `remember`（訊息直接提交萃取） | — | ✅ | 🔶 hooks＋extraction | **補便捷操作**（自建 extraction session 並 commit，背景執行） |
| auto-commit policy（idle/tokens 觸發） | — | ✅ | 🔶 hooks 5 點 | **補策略引擎**（非阻斷） |
| streaming policy trainer / Agent Evolution（cases→experiences→trajectories 學習） | — | ✅ | 🔶 consolidation 九階段 | 🚫 訓練 loop 不採用（超出 runtime 範圍）；**experiences→procedural 的 promotion 路徑**已在 consolidation 覆蓋，parity 驗證即可 |

### 3.4 Namespace / FS / URI

| 能力 | OV | UKMA | 決定 |
|---|---|---|---|
| scheme | `viking://` | `ukma://`（D4，拒 foreign） | **維持 ukma://**（ADR-INT-002 重新宣告 D4） |
| scope 模型 | resources / user / agent（＋temp/queue/upload 內部） | memory / session / skill / rule / document / live（`code` 唯讀） | **補 `resources` 公開共享 scope 語義**（account 共享＋per-directory/file ACL）；`agent` 共享＝skill 共享已覆蓋 |
| `~` home alias | ✅ server 端展開 | ✅ ADR-089 | 已覆蓋 |
| **path 變數**（`{calendar:today}` server 端 API 執行時渲染） | ✅ | ❌ | **port**（namespace 讀取面，server 端渲染） |
| **per-directory/file ACL**（direct/inherited/effective＋inherit/restricted） | ✅ | 🔶 tenant/project scope＋AuthZ | **port 細粒度 ACL**（scope registry 擴充或 `namespace.acl_*` 操作；deny-by-default 維持） |
| **L0/L1 sidecar**（`.abstract.md`/`.overview.md`，async bottom-up 生成、OKF frontmatter、>32 子項 stable sampling、embedding 只含 body＋白名單 metadata） | ✅ SemanticProcessor：**8 個觸發事件**（content_write/resource_ingest/skill_ingest/reindex/directory_refresh/content_copy/content_transfer_rebuild/semantic_refresh）；**freshness 政策**（total≤32 或 forced→REFRESH_NOW；否則 pending/total≥0.10→REFRESH_NOW，否則 MARK_PENDING）；`deterministic_sample` stride 取樣（`[(i*(n-1))//(limit-1)]`，穩定、保序、full-span）；embedding 文本＝body＋**僅 `directory` 欄位白名單**；exact 常量（max_file_content 30000、max_skeleton 12000、max_overview_prompt 60000、overview_batch 50、sample_limit 32、refresh_ratio 0.10、abstract 256、overview 4000） | ❌ | **port 至 memory-extraction**（`SemanticProcessor` 對等：消費 outbox 事件、async、deterministic sampling、8 觸發、freshness 政策、OKF frontmatter 驗證——UKMA C4 已驗收過 OKF 驗證，直接複用） |
| L2 on-demand 讀取 | ✅ | ✅ namespace read | 已覆蓋 |
| 內容儲存 | AGFS（localfs/s3fs/memory） | filesystem adapter（content-addressed `objects/<sha256>`） | 採用 UKMA adapter；**s3fs 後端**＝postgres/qdrant 類 adapter 擴充（C 級），非核心 |
| 檔案 id 穩定性（mv 時向量 re-key） | ✅ md5(account:uri) | ✅ move 改 uri＋vector 同步 | 已覆蓋（UKMA 更嚴：content-addressed） |
| grep / glob | ✅ | ✅ system.namespace_grep | 已覆蓋；**glob 確認**（缺則補 `system.namespace_glob`） |
| WebDAV / 終端命令 | — | ✅ WebDAV（ADR-083） | 採用 UKMA |
| 多租戶（Account/Cluster 配置、model identity create-only） | ✅ | 🔶 tenant/project | **parity 驗證**；缺口按現有 capability 協商框架補 |

### 3.5 Retrieval

| 能力 | OV | UKMA | 決定 |
|---|---|---|---|
| `find`（QUICK，單 query，min_score 預設 0.35） | ✅ | 🔶 五策略規劃器 | 採用 UKMA；**補 min_score 預設＋QUICK 快捷入口** |
| `search`（0–5 TypedQuery＋intent analysis＋THINKING rerank） | ✅ | 🔶 C3 planner＋**IntentExpander 鉗位無 LLM 實作** | **port LLM query planner**（session 摘要＋最近 N 訊息＋query→0–5 TypedQuery{context_type, intent, priority}；0 個＝閒聊不檢索） |
| `mode="context"`（token-budgeted 注入塊，per-query limit） | ✅ | ✅ context-engine budget | 已覆蓋（parity 驗證） |
| rerank（THINKING 2×limit candidates＋1 次 rerank pass） | ✅ | ✅ reranker port | 已覆蓋 |
| 全域向量搜尋 scope 約束（target 目錄＋context type＋權限＋metadata＋level，不遞迴導航） | ✅ | 🔶 | **補 level 約束**（L0/L1/L2 分層搜尋）＋metadata filter 對齊 |
| rule_search（active rules 召回，probability threshold 0.65） | ✅ | 🔶 rule domain 在 namespace | **補召回操作**（threshold 可配） |
| `query_expansion` / `dedup_turns` / `rewrite` | ✅ | 🔶 | **補**（planner 輸入側） |
| LangChain / MS Agent Framework 整合 | ✅ integrations/ | ✅ SDK（go/python/ts codegen） | SDK 已有；**framework adapter 🚫 不做**（agent 走 MCP/SDK，不走 framework wrapper） |

### 3.6 Skills / MCP tool registry

| 能力 | OV | UKMA | 決定 |
|---|---|---|---|
| skill 管理（SKILL.md＋scripts/＋.abstract/.overview） | ✅ | ❌ **TC2-skills 未 port** | **port**（namespace skill domain 已有 content map；補生命周期操作） |
| `add_skill`（文字/git/zip；唯一可變更 skill 的 tool） | ✅ | ❌ | **port**（scope 限定） |
| agent 共享 skill（`agent/skills/`） | ✅ | 🔶 skill 共享 | parity 驗證 |
| **MCP tool registry**（tool 定義註冊、`find_mcp_tools` 語義搜尋、`invoke_mcp_tool` 執行、憑證 server 端解析） | ✅ | ❌ | **port**（新 component：`mcp-tool-registry`；tool 定義進 vector＋metadata；invoke 經 gateway 授權鏈） |
| Live Context 節點（read 時執行綁定工具） | ✅ | ✅ live 10 操作 | 已覆蓋（parity 驗證） |

### 3.7 Session / Compile / Bot / Gateway

| 能力 | OV | UKMA | 決定 |
|---|---|---|---|
| session 生命週期＋commit | ✅ | ✅（ADR-064）＋hooks（ADR-067） | 採用 UKMA |
| **`ov compile` 編譯**（skill 驅動輸出：LLM Wiki / Knowledge Graph / Daily Report / Distillation） | ✅ | 🔶 C4 deterministic 層已 port；LLM 層＝擴充點 | **實現 LLM 層**（map/shuffle/reduce/finalize 最佳努力；skill 決定輸出形態；hash-conditional 寫維持） |
| **`--skill memory` 就地合併**（dedup/merge/split/compact，in-process 不走 bot） | ✅ | 🔶 consolidation 九階段 | **port 就地模式**（映射到 consolidation，保留 `memory_diff` 審計） |
| VikingBot 多步 agent | ✅ | 🚫 INV-13（每 turn＝1 context＋1 LLM call） | **維持 INV-13**；channels 以 adapter 掛 `ukma-bot`（P6 選項），不改核心 |
| **Channels**（Feishu/Slack/Telegram/Discord…） | ✅ 9 種 | ❌ | P6 選項（adapter 模式，feature-gated） |
| **Gateway**（OpenAI-compatible 代理） | ✅ **exact 循環順序（v2 核對）**：Recognize→**Replay**（先前注入的 decision text 逐字在 anchor 重附；prompt-cache 保護；upstream 變動則 strip thinking）→configure_tools→capture.open→**compact**（context_tokens≥threshold×window 觸發；DEFAULT_WINDOW=1,000,000、threshold 0.9、BACKOFF 60s、MEDIA_TOKENS=1600）→**Recall**（僅新 user message；預算=min(max_tokens, session_max_tokens−used)；門檻 **budget≥64 且 query 長≥3**）→remind→assemble→Forward（failover）→tool loop→**Save**（turn 結束）；**streaming：SSE relay（OV 本身已 streaming）** | 🔶 gateway 18 操作（v1 非 streaming） | **port 完整循環**（含 compact 觸發條件與 Recall 門檻）＋**SSE streaming 升級**（OV 已 streaming，UKMA 升級非追平） |
| 新對話注入（soul.md＋profile＋memory/skill catalog，4k budget） | ✅ **4000-token 預算＝profile＋skill catalog＋memory catalog；SOUL 整篇附加、在預算外**（v2 校正：v1 未記 SOUL carve-out）；bootstrap 檔案集＝AGENTS.md/SOUL.md/TOOLS.md/IDENTITY.md；soul.md 讀取 `viking://~/memories/soul.md` 5s timeout 回退本地 | 🔶 context-engine | 補 `soul` 靜態指令（不萃取不合併，映射 PM 的 `static` 旗標）＋**bootstrap 檔案集**（4 檔案靜態注入）＋**SOUL 預算外 carve-out** |
| **agent log ingestion**（claude_code / codex / cursor / hermes / **mimo** / openclaw / opencode / **workbuddy**） | ✅ **8 adapters** ⚠️（v1 記 6）：兩種 cursor 基座——JsonlLogSource（byte-offset cursor）、SqliteLogSource（(time,id) cursor，read-only）；DEFAULT_READ_LIMIT=100、256KiB 區塊 | ❌ | **port 至 ukma-hooks**（8 個 ingest source adapter→session→extraction 管道；cursor 語義保留；各 host 事件映射到 5 lifecycle 點） |
| 14 個 agent host 整合 / installer 目標 | ✅ **installer 20 agent targets** | ✅ 5 hosts | 現有 5 hosts 維持；**hooks installer 擴充 host 清單**（installer 冪等已具備；v2 校正：TS installer 實為 20 targets） |
| Web Studio | ✅ 20+ 頁 | 🔶 v0.2.0 browser surface | **擴充頁面**：compile / tasks / users / watches / skills / memories / retrieval / monitoring / request-logs / permissions / oauth / settings（§3.8） |

### 3.8 Surfaces / IDE / CI

| 能力 | TS | AI | UKMA | 決定 |
|---|---|---|---|---|
| MCP / LSP / CLI / HTTP surface | ✅ | ✅ | ✅ 4 surface＋5 host | 採用 UKMA |
| VS Code（Symbols/Memories 視圖、CodeLens callers/tests/complexity、hover、engine 自動下載） | — | ✅ | 🔶 vscode-extension | **擴充 extension**：LM tools 註冊（既有）＋CodeLens＋Symbols/Memories 視圖 |
| JetBrains（Code Vision、graph panel、一鍵 MCP 註冊） | — | ✅ | 🔶 jetbrains | 同上 parity |
| Visual Studio C# client | — | ✅ | ❌ | 🚫 不做（維持 5 hosts） |
| **GitHub Action PR review**（`--graph-only --run-tool pr_context`＋marker 更新 comment） | — | ✅ | 🔶 github-action/ 目錄存在 | **對齊 workflow**（UKMA 等價 flag 確認＋`.github/workflows/ukma-pr.yml`） |
| SDK（go/python/ts） | — | — | ✅ codegen | 已覆蓋（操作新增後自動 codegen） |
| npm 安裝器／自升級 | ✅ | ✅ | ✅ npm/ | 採用 UKMA 既有 |

### 3.9 儲存 / 索引 / 觀測

| 能力 | 上游 | UKMA | 決定 |
|---|---|---|---|
| 索引引擎 | SQLite（TS）/ RocksDB（AI） | 六 port＋6 adapter（DB-agnostic） | 採用 UKMA（**完全互通性結論：TS 與 AI 格式不相容，UKMA 也不讀兩者**—— importer 不實作，舊索引重新建） |
| 向量 model stamping（model＋settings 變動→背景重 embed） | ✅ AI | 🔶 embedding-engine profile registry（BGE-M3/Matryoshka） | **擴充 profile registry**：bge-small（384d 預設）、jina-code-v2（768d）、granite-97m（384d/32K）、static model2vec（256d，~100× 快）＋**stamp 機制**（三參數任一變動→背景重 embed，向量記錄 model＋settings） |
| `--full-body-embedding`（~50 行 body）/ `--split-identifiers`（`getUserById`→"get user by id"） | ✅ AI | ❌ | **port**（embedding-engine flag，預設 true） |
| 記憶體壓力跳過（<1.5GB→graph-only） | ✅ AI | 🔶 capability 協商 | 補策略（exact：`MODEL_MIN_FREE_BYTES=1.5GB`、avail==0→ProceedDetectionFailed、`CODEGRAPH_SKIP_MEMORY_CHECK` 旁路、embed 迴圈 1536MB 以下半 batch） |
| benchmark harness（LoCoMo / tau2 / RAG） | ✅ OV | ✅ ukma-bench | **port 三組 harness**（§10） |
| telemetry | ✅ TS（匿名） | 🔶 | 維持現有觀測；🚫 不新增 |

### 3.10 Traceability Engine（v2 新增——v1 完全未涵蓋）

UKMA 現況（源碼核對）：13 操作（TAPI-01…13）、6 個 `TraceKind`（Specifies/Implements/Verifies/References/Contradicts/DerivedFrom）、5 個 `EndpointKind`（Requirement/Code/Test/Document/Other）、`TraceState` 狀態機（Proposed→Validated→Accepted＋Rejected/Revoked 終態＋Stale；transition 矩陣由 19 個 test 固定）、`ValidityVector` 三維（§40.3：asserted/observed revision＋assessed_at＋evidence_refs）、15 變態封閉錯誤 enum、`MAX_TRAVERSAL_CANDIDATES=5000`／`MAX_IMPACT_DEPTH=10`、page 上限 200、etag＝`sha256(id+0x00+revision)[:8]`。

| 能力 | AI | OV | TS | UKMA | 決定 |
|---|---|---|---|---|---|
| 跨域 link 狀態機（propose→validate→accept；證據＋etag CAS＋scope 交叉檢查） | ❌（僅 memory invalidation flag） | ❌ | ❌ | ✅ TAPI-01…13＋5 級 scope（trace:write/verify/approve/read/admin） | **採用 UKMA**（上游零對等） |
| 三維有效性（historical/applicability/freshness 獨立） | 🔶 bi-temporal 雙時間軸＋provenance 欄位 | 🔶 freshness | ❌ | ✅ §40.3 規範性 | **採用 UKMA**；AI 雙軸映射（U2） |
| `DerivedFrom` 物化（derivation 記錄型：inputs/method/confidence/producer） | — | 🔶 experience_lineage（experience↔trajectory tag） | 🔶 PortSlice（build-time） | 🔶 **有 enum 無記錄型** | **port `DerivationProvenance` 記錄型**（U8；收斂 MediaProvenance/ImportProvenance 為特例） |
| code→memory 連結 | ✅ CodeLink（8 節點型＋relevance 0–1＋line_range） | — | — | ❌ | **port**（U1：`TraceLink(Implements/References＋Code endpoint)` 投影，非平行型） |
| auto-invalidation→revalidation 閉環 | 🔶 **單向**（flag 無 re-activate；review suggestion 型 0 呼叫點未接線） | — | — | ✅ **更強**：`observe_endpoint`→Stale→TAPI-12 佇列（永不 auto-accept、源不可用保持 stale＋診斷、回退重驗證） | **UKMA 勝出**；port AI 的 `SuggestedAction`/`CodeChangeType`（Deleted→Invalidate/1.0、SignatureChanged→Review/0.9）為 revalidation policy 輸入 |
| `trace.link.stale` 事件 | — | — | — | ❌ **缺口**（spec §36.2 必要清單、封閉 registry 無條目） | **P0/P1 補註冊**＋service 接 outbox |
| trace 事件 emit（5 個已註冊） | — | — | — | ❌ **缺口**（參考實作 0 處 outbox） | **P0/P1**：`TraceabilityService` 接 `OutboxPort`（registry 已宣告 `revalidate_stale` 使用 OutboxPort） |
| doc→code 交叉驗證（verify_design forward/reverse/both） | ✅ forward＝chunk 識別子→symbol_search 逐 claim；reverse＝public 符號是否被 file 記載 | — | — | 🔶 TAPI-09（無方向）＋`verify_consistency`（doc 內） | **單一實作**（§4.11）：`verify_design`＝`GapReport`＋coverage 的**查詢檢視**；判定結果 propose 成 `TraceLink`（非一次性報告） |
| design_gaps | ✅ gaps-only | — | — | ✅ TAPI-09（missing_implementation/missing_tests/stale_links/unverifiable 四桶） | **採用 UKMA**（桶更細；AI 行為＝子集，golden 對照） |
| coverage（授權分母、`unknown` 永不算 covered、零分母→`None` 而非 100%） | ❌ | ❌ | ❌ | ✅ TAPI-07（§35.1 規範） | **UKMA 獨有**（維持） |
| 跨版本快照 diff | ❌ | 🔶 memory_diff.json（operations＋skipped＋reason） | ❌ | ✅ TAPI-10（added/changed/removed） | **整合**（U3）：memory_diff＝audit 事件＋TAPI-10 快照檢視；skipped_operations（含 reason）進事件 payload |
| explain_with_evidence（token 預算＋access 統計＋Contradicted 勝出） | ❌ | — | — | ✅ TAPI-11（`CONTEXT_BUDGET_EXCEEDED`、`omitted_due_to_access`、結論 Supported/Contradicted/Insufficient） | **UKMA 獨有**（維持） |
| pr_context（PR 變更分類＋breaking caller 風險） | ✅ 4 段（base ref 解析含 CI detached-HEAD fallback、`--numstat`、`-U0` hunk 解析、per-function 分類 unchanged/signature_changed/body_changed；caller 僅算真實 `Calls` edge（排除 `Contains`）；**signature 變動才驅動風險**；test-caller 偵測） | — | 🔶 `affected --cross-tier`（BFS depth 5、skipTiers 預設） | 🔶 TAPI-08（無變更分類） | **port 變更分類層**（§4.12）：git diff→per-function 分類→TAPI-08 impact 輸入；CI marker comment 更新 |
| git mining | ✅ 3 工具＋10 pro 工具 | — | — | ❌ | 見 §3.1（port 至 memory domain） |
| 精確身份 recall（無 fallback） | — | ✅ tau2（task_signature 匹配） | — | 🔶 相似度 recall | **port policy flag**（U10：`exact_identity`/`relevance` 雙態） |
| `pro.security_trace_data_flow` | ✅ pro | — | — | ✅ pro | parity 驗證 |

**UKMA 現存跨域鏈（port 基礎，勿重複建設）**：session→memory（**最強鏈**：`SessionCommitHook`＋`ExtractionRequest`＋`Procedure.source_episodes` 強制＋`ClaimProposal.source_episodes`＋`ImportProvenance` ADR-098）、agent→memory（`AgentHook`）、memory→memory（fold 鏈＋`SemanticFact.evidence.source_group`＋`PROMOTION_MIN_GROUPS=3`／`PROMOTION_MIN_CONFIDENCE=0.65`＋revision 鏈）、derived-doc provenance（`MediaProvenance`/`MediaDescription` ADR-073）。§20.2 讀取契約（`evidence_refs`/`verification_state`/`INFERRED_UNVERIFIED` 標記）為 U2/U8 的載體。

---

## 4. 合併決定（重複能力 → 單一實作勝出）

### 4.1 符號搜尋 / 檢索 → UKMA `retrieval-engine`
不採用 TS 的 FTS5 分段字元法與 AI 的 0.3/0.5/0.2 固定權重；UKMA 的 RRF 融合＋PPR＋五策略規劃器已覆蓋其算語意，且 DB-agnostic。上游行為以 golden fixture 對照。

### 4.2 Context 組裝 → UKMA 三個既有操作＋explore 變體
`get_ai_context` / `get_edit_context` / `get_curated_context` 維持；**新增 `get_read_context`**（explore Read-equivalent：逐字 source＋行號＋輸出預算＋session 去重——這是 TS `codegraph_explore` 的獨有價值，AI 版是 metadata 導向，兩者取長）。

### 4.3 Watch → 單一 watcher
TS 的適應式 debounce＋worktree mismatch＋git hooks 選裝，與 AI 的 BranchWatcher，合併為 UKMA indexing-engine 單一 watcher 實作；`--watch` daemon 語義維持。

### 4.4 Memory → Fractal Memory 五 Kind 映射
| codegraph-ai MemoryKind | → Fractal | 理由 |
|---|---|---|
| `architectural_decision` | **SM**（fact：decision/rationale/alternatives） | 陳述性知識 |
| `debug_context` | **EM**（episode：problem→root_cause→solution 有時間軸） | 情境性 |
| `known_issue` | **SM**（fact：severity/workaround/tracking_id） | 陳述性 |
| `convention` | **PM**（procedure：pattern/anti_pattern） | 程序性 |
| `project_context` | **SM**（fact：topic/tags） | 陳述性 |

OpenViking memory types（profile/preferences/entities/events/cases/trajectories/experiences）映射：profile→PM（`static`，即 `soul.md` 對等）、preferences→SM、entities→SM、events→EM、cases→EM（promotion 路徑→PM，即 experiences→procedural）、trajectories→EM、experiences→PM。**bi-temporal** 加為 `ValidityVector` 對齊的 metadata（U2；不進 FSRS 計算）；**CodeLink** 依 U1 不建立 memory-domain 平行型，而是 `TraceLink`（Code endpoint）的投影，auto-invalidation 經 `observe_endpoint`→Stale→revalidation 佇列（見 §4.9）。

### 4.5 Docs → UKMA doc domain
`verify_design`→`verify_consistency`（補 code 維度）；`design_gaps` 新操作；`generate_architecture_doc` 接線 code graph 事實 port。

### 4.6 FS / URI → `ukma://`（D4 重新宣告）
scope 映射表：`viking://resources/*`→`ukma://document|resources`（新公開 scope 語義）、`viking://user/{uid}/*`→`ukma://`（user 根＝tenant/project scope）、`viking://agent/skills`→skill 共享 domain。`~` 維持 ADR-089。path 變數、ACL、L0/L1 sidecar 按 §3.4 補。**不引入 `viking://` scheme**——golden test 不動。

### 4.7 儲存格式
TS 與 AI 的索引**不相容且不互通**（SQLite/FTS5 vs RocksDB/HNSW、per-project vs 全域、無向量 vs 有向量）。UKMA 不實作 importer：舊使用者遷移＝重新 build index（`ukma index`），以 `ukma-pack` 提供專案間可攜容器作為替代路徑。**不雙向維護任何舊格式。**

### 4.8 Gateway → UKMA gateway domain
v1 非 streaming → 升級：Replay/Recall/Save/compaction 四段 loop＋streaming；既有 18 操作保持兼容（新增操作走新 registry 條目）。exact 循環順序與門檻見 §3.7。

### 4.9 連結有效性 → Traceability 單一模型（U1＋U2，v2 新增）
CodeLink（AI）不進 memory-domain 平行型：`code` 端點以 `TraceKind::Implements`／`References`＋`EndpointKind::Code` 表達；`relevance` 映射 link `confidence`；`line_range` 進 evidence `source_ref`。AI 的 auto-invalidation 4 觸發點映射 `observe_endpoint`（head 移動→`Stale`）＋新 `trace.link.stale` 事件＋memory 域 review flag；**AI 未接線的 restore 半邊由 UKMA TAPI-12 補齊**（永不 auto-accept、源不可用保持 stale＋診斷、源回退則重驗證）。AI `TemporalMetadata` 映射：valid time→`CurrentApplicability`＋asserted revision；transaction time→link 時間戳＋revision 鏈；provenance（commit_hash/version_tag）→asserted revision＋evidence_refs。memory 域讀取時 `ValidityVector` 經 §20.2 讀取契約返回（`staleness`/`verification_state`）。

### 4.10 Derivation 記錄 → 單一 `DerivationProvenance`（U8，v2 新增）
新記錄型（進 memory-domain）：`inputs`（artifact refs＋hashes）、`method`（extract/compile/derive/merge）、`confidence`、`producer`（agent/host/compile job）、`source_hash`／`target_hash`、`produced_at`。`TraceKind::DerivedFrom` 的 link 以該記錄型為 evidence；`MediaProvenance`（ADR-073）與 `ImportProvenance`（ADR-098）收斂為其特例（不刪舊型，標記 deprecated alias）；OV experience_lineage（experience↔trajectory tag）映射為 `DerivedFrom` links＋tag。新事件 `memory.derivation.recorded`（U3 審計）。

### 4.11 verify_design / design_gaps → GapReport 單一實作（v2 新增）
不新增 `verify_design` 平行操作：`verify_design`＝`GapReport`（TAPI-09）＋coverage（TAPI-07）的**查詢檢視**——forward＝doc chunk 識別子→graph 節點→link 存在且 `Applicable`；reverse＝public 符號是否被 doc 涵蓋；both＝兩向。判定結果**propose 成 `TraceLink`**（SPECIFIES／REFERENCES＋Document→Code endpoints，evidence＝chunk id＋confidence），不是一次性報告——這樣 design 驗證的結果可覆蓋、可 revalidate、可審計。`design_gaps` 即 `GapReport.missing_implementation` 桶的讀取。

### 4.12 pr_context → 變更分類層＋trace impact（v2 新增）
port AI 的 4 段 git diff 管道為 code domain 的 `change_classify` 層：base ref 解析（含 CI detached-HEAD fallback）→`--numstat`→`-U0` hunk 解析→per-function 分類（unchanged／signature_changed／body_changed）；caller 統計僅算真實 `Calls` edge（排除 `Contains`）；**signature 變動才驅動風險**；test-caller 偵測。分類結果作為 `analyze_change_impact`（TAPI-08）的 changed-endpoint 輸入；`affected --cross-tier`（TS，BFS depth 5、skipTiers 預設）併入。CI marker comment 更新為獨立 op（寫入層走 code domain，不改 traceability）。

### 4.13 memory_diff → 審計事件＋TAPI-10 快照（U3，v2 新增）
memory_diff.json 不進 domain 私有結構：extract/consolidation 的 adds/updates/deletes 經 event registry（含 skipped_operations＋reason）；跨版本 diff 讀取＝TAPI-10 `compare_revisions`（快照對照 added/changed/removed）。OV 兩階段 commit 語義對齊：Phase 1 同步（persist intent＋raw、回 task id）、Phase 2 背景（summary＋extraction＋diff 審計）。

### 4.14 Merge 安全政策＋雙 recall 政策（U9＋U10，v2 新增）
OV merge 安全政策（合併僅同 identity；過大／混合 split；compact 僅重複措辭；**永不 drop／weaken／generalize 事實**）化為 consolidation/merge gate 的 assertable invariants（golden test 斷言：merge 前後 fact 集合不縮減、confidence 不降低）。recall 加 `policy` flag：`exact_identity`（task_signature 精確匹配、無 fallback——tau2 行為）與 `relevance`（相似度＋門檻）；禁止隱含混合，gateway 依 caller 宣示的 policy 路由。

---

## 5. 目標架構（增量視角）

```mermaid
flowchart TB
  subgraph NEW["本提案新增/擴充（粗體）"]
    SP["<b>SemanticProcessor</b><br/>（memory-extraction：L0/L1 sidecar 生成）"]
    IPL["<b>IntentPlanner LLM</b><br/>（retrieval-engine：0–3 展開查詢，fail-closed）"]
    CL["<b>CodeLink 投影</b><br/>（TraceLink Code endpoint＋auto-invalidation→revalidation）"]
    SK["<b>Skill Domain 生命周期</b><br/>（TC2 port）"]
    MTR["<b>MCP Tool Registry</b><br/>（tool 定義＋find/invoke）"]
    GW2["<b>Gateway 擴充</b><br/>（recall/replay/save/compaction＋streaming）"]
    LI["<b>Log Ingestion</b><br/>（ukma-hooks：8 host adapters）"]
    FS2["<b>Fabric 擴充</b><br/>（framework synthesizers ×36＋51 pass＋SFC 語言）"]
    BRW["<b>單一 Watcher</b><br/>（三級 debounce＋HEAD＋git hooks）"]
    TRC["<b>Traceability 接線</b><br/>（outbox emit＋trace.link.stale＋CodeLink 投影＋DerivationProvenance＋GapReport 檢視）"]
  end
  subgraph EXIST["UKMA 既有（不重複維護）"]
    REG["Contracts（SCHEMA_CLOSED）"]
    GW["Gateway（registry 派生）"]
    CI["Code Intelligence"]
    DI["Document Intelligence"]
    MEM["Fractal Memory"]
    NS["ukma:// Namespace"]
    CORE["retrieval / embedding / context engine"]
    TAPI["Traceability 13 操作＋6 kind＋三維有效性"]
    STORE["6 Ports + 6 Adapters"]
  end
  GW --> IPL
  GW --> GW2
  GW2 --> CORE
  CI --> FS2
  CI --> BRW
  MEM --> CL
  MEM --> SK
  NS --> SP
  NS --> MTR
  CORE --> SP
  LI --> MEM
  SP -.->|events| CORE
  CL -.->|Code endpoint 投影| TAPI
  DI -.->|verify_design 判定 propose| TAPI
  TAPI -.->|trace.link.stale / revalidation| CI
  TRC --> TAPI
  TRC -.->|DerivationProvenance| MEM
  REG -.->|operation registry| GW
  CORE --> STORE
```

**不新增獨立產品**：所有 port 落進既有 crate 的既有邊界（`memory-extraction`、`retrieval-engine`、`memory-domain`、`code-intelligence/synthesis`、`indexing-engine`、`ukma-hooks`、`ukma-server/gateway`），不建立平行 subsystem——這是「合併相似功能」的結構性保證。

---

## 6. 新增/擴充契約清單（contract-first，ADR-INT-003 附錄）

> 命名遵循 `ukma.<domain>.<op>.v1`；全部需 15 欄位＋wire schema＋scope。

| 類別 | 操作 | 來源 |
|---|---|---|
| code | `get_read_context`（explore 變體：逐字 source＋行號＋輸出預算階梯表＋session prove-it 去重） | TS explore |
| code | `affected_cross_tier`（BFS depth 5、skipTiers 預設） | TS `--cross-tier` |
| code | `analyze_complexity`、`find_hot_paths`、`find_dead_imports`、`find_by_signature`、`find_by_imports`、`find_entry_points`、`search_by_pattern`、`search_by_error`（8 項） | AI tools |
| code | `dead_code`、`find_implementors`（型別階層）、`parameter_flow`（3 項 v2 新增） | TS 獨有 |
| code | `change_classify`（git diff 4 段→per-function 分類）＋`pr_context` 檢視 | AI pr_context |
| code | `mining_history`（全倉）、`mining_history_file`（單檔）、`search_git_history`（3 項 v2 新增） | AI git_mining |
| traceability | **事件補註冊**：`trace.link.stale`（spec §36.2 必要、registry 缺）＋**service 接 `OutboxPort`**（5 事件 emit） | v2 缺口修復 |
| traceability | `revalidation_policy_set`（AI `SuggestedAction`/`CodeChangeType` 為 policy 輸入） | AI review suggestion |
| traceability | `derivation_record`／`derivation_get`（`DerivationProvenance`，U8） | v2 新增 |
| traceability | `design_verify`（GapReport＋coverage 檢視，forward/reverse/both；判定 propose 成 `TraceLink`） | AI verify_design 收斂 |
| code | `impact` 加 `cross_project` 參數（走 federation） | AI |
| code | `branch_rescan`＋`index_adaptive_sync` flag | AI / TS |
| doc | `design_gaps`、`verify_design`（code 維度） | AI |
| doc | `generate_architecture_doc` 接線 code facts port | AI |
| memory | `memory_code_link` / `memory_code_unlink`（**`TraceLink` 投影**，U1——非平行 link 型）、`memory_validity_set`（bi-temporal→`ValidityVector`，U2） | AI（收斂） |
| memory | `memory_diff`（審計讀取＝事件＋TAPI-10 快照，U3） | OV（收斂） |
| memory | `recall_policy_set`（`exact_identity`/`relevance`，U10）、`merge_gate` 安全斷言（U9） | tau2 / OV merge 安全政策 |
| memory | `remember`、`session_auto_commit_policy_set` | OV |
| namespace | `acl_get` / `acl_set`（細粒度）、`render_path_vars`、`glob` | OV |
| namespace | `abstract_generate` / `abstract_status`（SemanticProcessor 觸發與查詢） | OV |
| skill | `skill_create` / `skill_update` / `skill_remove` / `skill_list` / `skill_read`（TC2） | OV |
| mcp_tool | `mcp_tool_register` / `mcp_tool_find` / `mcp_tool_invoke` / `mcp_tool_unregister` | OV |
| gateway | `gateway_recall_policy_set`、`gateway_replay`、`gateway_save`、`gateway_compact`＋streaming 升級 | OV gateway |
| hooks | `hook_ingest_source`（**8** host adapter 註冊，兩種 cursor 基座） | OV ingest |
| gateway | recall `policy` flag 路由（U10）＋**SSE streaming**＋compact 觸發條件（window 1M／threshold 0.9）＋Recall 門檻（budget≥64、query≥3） | OV gateway |
| doc | 攝取 **prompt-injection guard**（`INJECTION_NEEDLES` 對等；U6）＋chunk id 穩定性（FNV-1a 對等） | AI docs store |
| namespace | `bootstrap_inject`（AGENTS/SOUL/TOOLS/IDENTITY 靜態注入集；SOUL 預算外 carve-out） | OV bootstrap |
| system | `graph_only` flag、`run_tool` one-shot（確認既有，缺則補） | AI |
| embedding | model profile registry 擴充（4 個 profile＋stamp）＋`full_body` / `split_identifiers` flags | AI |
| compile | `compile` LLM 層（skill 驅動輸出）＋`compile_memory_consolidate`（就地模式） | OV |

**預估新增 ~45–55 操作**（244→~295）＋2 事件＋1 記錄型，含 11 項 code 分析/mining 工具、3 項 traceability 新操作＋2 事件修復、5 項 skill、4 項 mcp_tool、4 項 gateway 擴充。pro 29 維持現狀（parity 驗證缺項才補）。

---

## 7. ADR 清單

| ADR | 決定 | 影響 / Superseded | 狀態 |
|---|---|---|---|
| **ADR-INT-001** | UKMA 為唯一 knowledge runtime；codegraph / codegraph-ai / OpenViking 降級為 parity oracle（pin SHA＋golden fixtures，不再是平行產品） | 新增；不推翻任何既有 ADR | ADOPTED |
| **ADR-INT-002** | 重新宣告 D4：`ukma://` 為唯一 scheme；OpenViking URI 語義以映射表 port（§4.6），**不引入 `viking://`** | Supersede 對 D4 的「整合即 viking 化」預期（維持原決策） | ADOPTED |
| **ADR-INT-003** | 新增操作契約批次（§6 清單，含 15 欄位＋scope＋error＋event） | SCHEMA_CLOSED 例外流程（依 spec §19.3） | ADOPTED |
| **ADR-INT-004** | **（v2 修正）**CodeLink 不進 memory-domain 平行型，以 `TraceLink`（Code endpoint）投影表達（U1）；auto-invalidation 經 `observe_endpoint`→Stale→TAPI-12 佇列（flag 非刪除、永不 auto-accept）；bi-temporal 映射 `ValidityVector`（U2，不進 FSRS） | 新增；落實 spec §20.2 跨域關係唯一寫權限 | ADOPTED |
| **ADR-INT-005** | SemanticProcessor 落 memory-extraction：消費 outbox 事件、async bottom-up、OKF frontmatter、>N 子項 deterministic stable sampling、embedding 只含 body＋白名單 metadata；`.abstract.md`/`.overview.md` 為 sidecar（ls 隱藏、read 可見 raw） | 新增；C4 的 OKF 驗證器複用 | ADOPTED |
| **ADR-INT-006** | embedding-engine profile registry 擴充（bge-small/jina-code-v2/granite-97m/static model2vec）＋model stamping（三參數變動→背景重 embed）＋`full_body` / `split_identifiers`＋記憶體壓力降級策略 | 擴充既有 registry 機制 | ADOPTED |
| **ADR-INT-007** | framework synthesizer 擴充（B2→B3：**36 resolvers＋~49 synth passes**＋SFC 模板語言）；維持 INV-11（level label、永不 static_exact）＋parity gate 概念（ADR-INT-013：grammar 版本 parity gate＋dynamic-boundary 報告） | 擴充 ADR-079 設計 | ADOPTED |
| **ADR-INT-008** | skill domain 生命周期（TC2 port）：SKILL.md＋scripts/＋L0/L1 sidecar；`add_skill` 為唯一變更入口（scope 限定）；agent 共享＝skill 共享 domain | TC2-skills 由「未 port」轉「已排程」 | ADOPTED |
| **ADR-INT-009** | gateway 擴充（recall/replay/save/compaction＋streaming）；Replay 逐字放回先前注入 block（保護 prompt cache）；Save turn 結束即寫 session；既有 18 操作兼容 | 升級 gateway v1 | ADOPTED |
| **ADR-INT-010** | agent log ingestion 經 ukma-hooks（**8** host adapter，兩種 cursor 基座）；事件映射到既有 5 lifecycle 點；ingest source adapter 不繞過 gateway 授權鏈 | 擴充 ADR-067 | ADOPTED |
| **ADR-INT-011** | **Traceability 接線**：`trace.link.stale` 補註冊（spec §36.2 必要清單）＋`TraceabilityService` 接 `OutboxPort`（5 事件 emit）＋CodeLink 投影＋`DerivationProvenance` 記錄型（U1/U2/U8；`MediaProvenance`/`ImportProvenance` 收斂為特例） | 修復 spec 與 registry 落差；新增 2 事件＋1 記錄型 | ADOPTED |
| **ADR-INT-012** | **單一 watcher**（U4）：檔案事件（三級 adaptive debounce）＋`.git/HEAD` watcher（2s）＋git hooks（post-commit/merge/checkout）三源汇入 indexing-engine；TS 無 BranchWatcher 事實校正（其 branch 切換＝hook＋worktree mismatch 偵測） | 取代分散 watcher 計劃 | ADOPTED |
| **ADR-INT-013** | **抽取 gate**（U5）：引擎 capability 協商＋per-file 透明 fallback＋grammar 版本 parity gate（CI 強制）＋dynamic-boundary 誠實報告 | 擴充 ADR-079 設計；INV-11 維持 | ADOPTED |
| **ADR-INT-014** | **merge 安全政策＋雙 recall 政策**（U9/U10）：consolidation/merge gate assertable invariants（fact 集合不縮減、confidence 不降低）；recall `policy` flag（`exact_identity` 無 fallback／`relevance`） | 新增 | ADOPTED |

> **採納記錄（W-1.1，2026-12-13）**：ADR-INT-001…014 全數 DRAFT v2 → **ADOPTED**；D4（`ukma://` 唯一 scheme）、AGPL 邊界（C-a 預設／C-b feature-gated／C-c 禁止）、SCHEMA_CLOSED 例外流程（spec §19.3）重新宣告確認。採納明細見 `docs/migration/ledger/adr-int-adoption.yaml`。

**AGPL 邊界（不變）**：C-a 預設／C-b feature-gated／C-c 禁止。`memory-extraction` 的 LLM 層與 compile LLM 層為 C-a（clean-room，依上游 *行為* 文檔重寫，不搬代碼）。

---

## 8. 分階段路線圖

| Phase | 內容 | 出口準則 |
|---|---|---|
｜ **P0 治理修復** | 恢復 `docs/migration/ledger/`（spec §4 格式）；pin 三個上游 SHA；重建 golden fixtures；**MIG-01 → PASS**；`tristream.rs` ported list 更新；**traceability 治理修復**：`trace.link.stale` 補註冊＋`TraceabilityService` 接 `OutboxPort`（ADR-INT-011） | MIG-01 PASS；ledger 完整；contract-check 0 failed；5 trace 事件 emit 有 golden test |
｜ **P1 契約批次** | ADR-INT-003 全量契約（registry＋scope＋error＋event＋wire schema，含 §6 新增行）；SDK codegen | `ukma-contract-check` 通過；244→~295 操作註冊 |
｜ **P2 Memory & Namespace** | CodeLink 投影（`TraceLink`，U1）＋auto-invalidation→revalidation 閉環、bi-temporal→`ValidityVector`（U2）、`DerivationProvenance`（U8）、SemanticProcessor（L0/L1，8 觸發＋freshness 政策）、memory_diff 審計（U3）、merge gate（U9）、recall policy（U10）、remember、auto-commit policy、ACL、path 變數、glob、rule_search、bootstrap 注入集 | MAPI 矩陣擴展通過；L0/L1 golden 對照 OV 行為；U1–U10 斷言有 test |
| **P3 Code Intelligence** | framework synthesizers（**36 resolvers＋~49 passes**＋SFC 語言，**最大單項**）、cross-tier affected、**單一 watcher**（U4：三級 debounce＋HEAD＋git hooks）、3 項新分析操作（dead_code/find_implementors/parameter_flow）＋8 項分析操作＋3 項 git mining、dynamic-boundary 報告（U5）、WAL valve（U7）、edge 唯一身分索引、graph-only/run-tool 確認、embedding profile 擴充＋stamp | tristream B3 ported list；synthesis parity gate（grammar 版本一致性）；watcher 回歸測試 |
| **P4 Retrieval & Skills** | LLM intent planner（0–5 TypedQuery）、skill domain（TC2）、MCP tool registry、min_score/QUICK、level 約束 | planner golden（0 個 query＝閒聊）；skill 生命周期測試 |
| **P5 Compile & Gateway** | compile LLM 層（skill 驅動 4 種輸出＋就地 memory 合併）、gateway recall/replay/save/compaction＋streaming、log ingestion adapters | LoCoMo 記憶評估對照 OV 基準；gateway prompt-cache 保持測試 |
| **P6 Surfaces** | Web Studio 頁面擴充（12 頁）、VS Code/JetBrains 功能 parity、GitHub Action workflow 對齊、hooks installer host 清單擴充、（選項）bot channels adapters | 各 surface 驗收命令通過 |
| **P7 驗收** | LoCoMo / tau2 / RAG（Qasper/SyllabusQA/FinanceBench）harness 跑 UKMA；capability→API→test 閉合矩陣更新；244→~295 覆蓋率 100%；U1–U10 斷言全綠 | 基準達標（對照 OV 已發表三框架結果）；spec §36 矩陣更新；§43 gate 全綠 |

**依賴序**：P0→P1 嚴格前置；P2/P3 可並行；P4 依賴 P2（SemanticProcessor 提供 L0/L1 給 level 搜尋）；P5 依賴 P4（planner 給 gateway recall）；P6 依賴 P2–P5 的操作；P7 收尾。

---

## 9. AGPL 邊界與誠實邊界

1. **C-a 預設**：所有 port 依上游*行為*（docs/concepts、README、golden 行為）clean-room 重寫；上游代碼不進入 UKMA 樹；copy-detection gate 維持。
2. **C-b feature-gated 非預設**：若某 slice 需引用 AGPL 行為的具體實作細節（非公開文檔），走 C-b（feature-gated、非預設編譯）。
3. **C-c 禁止**：代碼合併需記錄在案的用戶同意——本提案不申請。
4. **誠實邊界維持**：synthesized edge 永不 `static_exact`（INV-11）；port 未接線時 `ModelUnavailable` 拒絕（不靜默降級）；capability gap 報告；LLM 抽取帶驗證狀態（spec §1.2 非目標）；8 語言語法偏差以 golden fixture 量測；PDF 無 OCR；bot 維持 INV-13。
5. **向量 model stamping**（port 自 AI）：向量記錄 model＋settings；三參數變動→背景重 embed；記憶體不足→graph-only 降級（可繞過 flag 維持）。

---

## 10. Parity 與驗收

1. **tristream ported list**：B2 18/19（剩 `TB2-resolution-engine`）→ 本提案 P3 補 B3；C2 4/6（剩 `TC2-skills`、`TC2-federation`）→ P4 補 TC2-skills、TC2-federation 維持「僅設計」（federation 實作另案）。
2. **Golden fixtures**：每項 port 的 slice 對照上游 pin SHA 的行為快照（搜尋結果排序、L0/L1 形狀、compile 輸出形狀、session diff 審計形狀）。
3. **Benchmarks**（P7）：
   - **LoCoMo**：記憶評估（對話→session→commit→萃取→召回→答題）——對照 OV 已發表（2026-05-29 報告，**三框架**，v2 校正：v1 僅記 Claude Code）：OpenClaw 24.20%→82.08%、Hermes 33.38%→82.86%、Claude Code 57.21%→80.32%；
   - **tau2-bench**：Retail/Airline 任務成功率——對照 70.94%→77.81% / 54.38%→66.25%；OV 多 agent 用**隔離槽**（slot N→port 1933+N/18790+N/1944+N）、預設 `--commit-concurrency 200 --epochs 2 --trials 8 --train-trials 1`；
   - **RAG**：Qasper / SyllabusQA / FinanceBench（F1、evidence Recall、Qasper 0–4 judge、延遲、tokens）；gen/eval 步驟的 `all`/`del` **會遞迴刪除 `viking://resources`**——UKMA 對等實作必須保留該行為的**顯式確認**（danger 操作非靜默）。
   - 注意（沿自 OV benchmark 原則）：memory 評估與 RAG 評估是兩件事，不可互代。
4. **契約閉合**：spec §36 capability→API→test 矩陣更新至 ~295 操作 100% 覆蓋；port-parity `verified=true` 維持；U1–U10 整合不變量 golden test 全綠。

---

## 11. 風險與緩解

| 風險 | 緩解 |
|---|---|
| P3 synthesizer 擴充工作量大（36 resolvers＋~49 passes＋8 SFC 語言） | 依使用頻率排序分批（router 類優先）；每批獨立 parity gate，可增量發布 |
| LLM 層（intent planner / compile / SemanticProcessor）非決定性 | deterministic 層先行（C4 已具備）；LLM 層最佳努力＋驗證狀態標記；golden 用 seed/固定模型快照 |
| SCHEMA_CLOSED 下 ~45–55 新操作的審查成本 | P1 單一批次 ADR（§6 表即審查內容）；scope 全部 deny-by-default |
| ledger 缺失導致「移植狀態」不可證 | P0 先行；MIG-01 不 PASS 前，其他 phase 的完成宣稱僅能依賴 tristream＋gate 測試 |
| 舊使用者索引遷移 | 不實作 importer（§4.7）；`ukma index` 重建＋`ukma-pack` 可攜容器；發布說明明講 |
| AGPL 邊界侵蝕（port 時無意識搬代碼） | copy-detection gate＋C-a 審查 checklist＋PR 標記 port 來源（上游 SHA＋行為引用） |
| gateway streaming 升級的兼容風險 | 既有 18 操作 wire 不變；streaming 走新操作；client SDK 版本化 |

---

## 附錄：上游 Pin（P0 鎖定）

| 上游 | Pin | 角色 |
|---|---|---|
| codegraph（TS） | `590c2ca7dd7b37bd1d41caf45fac535b6522f969`（spec 既有）；**v2 盤點基準**＝本次調查的 HEAD；tri-stream registry slice pin＝`2571b3d1`（2026-12-12 實測）——三者關係（spec pin vs slice pin vs 盤點 HEAD）須於 P0 對齊並記錄 | parity oracle |
| codegraph-ai（Rust） | P0 鎖定 HEAD（本次調查基準） | parity oracle |
| OpenViking | P0 鎖定 HEAD（0.3.22 基準）；tri-stream slice pin＝`1ba89eaf`（2026-12-12 實測） | parity oracle |
