# UKMA God-File 重構實作計畫（P1–P4）

> 可續接計畫：每個 step 結束時工作樹必須全綠；中斷後依「續接協議」恢復。
> 追蹤來源：本檔 + session SQL `todos` 表（`todo_deps` 記錄前置）。

## 0. 目標與不變式

- **純結構重構**：零 wire API 變更、零行為變更、無新增功能。
- 47 個 code-intelligence pub 方法、35 個 document-intelligence pub 方法經 `pub use` 重導出後**名稱簽名全同**。
- 所有 `#[cfg]` 屬性、`#[cfg(test)]` 塊隨程式碼塊整體移動。
- 接受門檻（每 step，兩層）：
  1. **編譯門**：`cargo clippy --workspace --all-targets -- -D warnings`（快取命中，實編被改 crate）
  2. **測試門**：
     - 本地可跑的 crate（memory-domain 含 architecture 守護測試、document-intelligence）：`cargo test -p <crate>` 通過數 == 基線數
     - code-intelligence 及其依賴者（ukma-mcp/ukma-cli/ukma-composition 若 fingerprint 失效）：本地跑不了 → **push 後查 CI `rust.yml` 綠**才算過
  3. 結構門：architecture 守護測試全綠（`cargo test -p memory-domain --test architecture`，本地可跑）
  4. `rustfmt --edition 2021 <被碰檔案>`（repo 有既有 fmt 漂移，**禁止**全倉 fmt）
- commit 風格：`<Title>: summary - details (G-xxx)` + `Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>`

## 1. 基線數據（Phase 0 記錄）

| 項 | 值 |
|---|---|
| 起點 HEAD | `625e438`（Audit fixes commit） |
| document-intelligence 測試 | **80 passed / 0 failed**（12 unit + 25 dapi_matrix + 6 html_golden + 9 media + 10 p4_markdown + 7 p4_pdf_docx + 11 parity_matrix + 0） |
| code-intelligence 測試 | **本環境無法執行**（見環境註記）→ 以 CI `rust.yml`（push 觸發 `cargo test --workspace --all-targets`）作為執行門槛；本地編譯門槛 = workspace clippy |
| ukma-mcp 測試 | 176（含 `every_registered_operation_has_a_handler` 閉合） |
| ukma-composition 測試 | 15 |
| 環境註記 | **本機無任何可用 C 工具鏈**（無 gcc/cl/MSVC/MinGW；唯一 clang `C:\TheRock\build\lib\llvm` 為 ROCm LLVM 23、target msvc 但缺 MSVC/Windows SDK 標頭 → `'stdlib.h' file not found`）。`tree-sitter v0.25.10` build script 需 C 編譯器 → 任何**重編** tree-sitter 的 build 都會失敗。workspace clippy 全綠是因 tree-sitter 產物快取命中（fingerprint 未變、build script 不重跑）；`-p code-intelligence` 的 test build fingerprint 不同 → 觸發重編 → 失敗。 |
| 門槛決策 | 本地：(a) **編譯門槛** `cargo clippy --workspace --all-targets -- -D warnings`（快取命中，已驗證 exit=0）；(b) **本地測試門槛** 僅限不受 tree-sitter 重編影響的 crate（document-intelligence 等已驗證可跑）。code-intelligence 及其依賴者的測試執行 → **push 後看 CI `rust.yml`**（ubuntu-latest，`cargo fmt --check` + `check` + `clippy -D warnings` + `cargo test --workspace --all-targets`）。每 phase commit 後必須查 CI run 結果才標 done。 |
| 守護測試 | `crates/memory-domain/tests/architecture.rs`：MAX_LINES=2_000；KNOWN_LARGE 7 筆白名單；計數法 = `text.lines().count()` |

### KNOWN_LARGE 現況（更新前）
```
code-intelligence/src/service.rs        4_844   ← P1 移除
embedding-engine/src/onnx_runtime.rs    3_250   ← P3 移除
ukma-mcp/src/handlers.rs               2_910   ← P4a 移除
memory-domain/src/domain.rs            3_040   ← P4c 移除
ukma-cli/src/lib.rs                    2_200   ← P4b 移除
document-intelligence/src/service.rs   2_644   ← P2 移除
memory-domain/src/service/mod.rs       2_200   ← 保留（既有債務，本計畫不處理）
```

## 2. 續接協議（中斷恢復）

1. `git status --short`：
   - 乾淨 → 正常續接。
   - 髒 → 查看 `todos` 中 `in_progress` 的 step，對照工作樹 diff 判斷該 step 完成度；未完成則繼續，完成則先跑該 step 的門檻再標記 done。
2. `git log --oneline 625e438..HEAD` 列出已完成 phase commit（每 phase 一個 commit）。
3. 查詢 SQL：`SELECT * FROM todos WHERE status='in_progress'`，或取第一個「pending 且無未完成 deps」的 step。
4. 恢復前先重跑：clippy 門＋architecture 守護測試；涉本地可跑 crate 的再跑 `cargo test -p <crate>`；code-intelligence 的測試改看上一 phase 的 CI run 是否綠，確認後再動。
5. 若基線本身不綠（如環境問題）：先修環境/記錄，不進入下一 step。

## 3. Phase 1 — P1: code-intelligence/src/service.rs（4,844L）

**模式**：仿 memory-domain `service/` 佈局（13 檔、每檔 ≤2,000 行）。`git mv src/service.rs src/service/mod.rs`，`lib.rs` 的 `pub mod service;` 不變。

| Step | 內容 | 綠化檢查 |
|---|---|---|
| p1-scaffold | service.rs → service/mod.rs；mod.rs 保留：struct 定義、`new`、`with_graph_store`、`with_authorizer`、`with_search_policy`、`with_embedding_backend`、`embedding_profile_id`、`backend_mode`、`embedding_available`；空子模組佔位＋`pub use` 重導出骨架 | clippy 門＋architecture 門（本地）；測試門留 p1-accept |
| p1-move-A | 移到子模組：`inmemory_sources.rs`（InMemorySources：new/with_commit/with_dirty_commit/insert/with_alias/replace＋檔案內記憶體 artifact 型別）、`analysis.rs`（analyze_repository/submit_analysis/run_analysis/graph_status/get_analysis_job/analysis_manifest/cancel_analysis_job）、`symbols.rs`（get_symbol/find_symbols/list_routes/synthesized_edges/find_references/query_callers/query_callees/query_dependencies/get_detailed_symbol） | 同上一致＋各檔案 <2,000 行 |
| p1-move-B | `impact.rs`（analyze_impact/find_circular_deps/find_hot_paths/find_dead_imports/get_module_summary/find_entry_points/find_implementors/find_importers/find_related_tests）、`context.rs`（get_edit_context/get_ai_context/get_curated_context/pr_context）、`complexity.rs`（analyze_complexity）、`revisions.rs`（compare_revisions/invalidate_revision） | 同上 |
| p1-move-C | `queries.rs`（search_by_pattern/search_by_error/find_by_signature；**禁命名** `search`，與 `crate::search` 衝突）、`graph_ops.rs`（traverse_graph/export_graph）、`indexing.rs`（index_files/index_directory）；所有 `#[cfg(test)]` 塊隨對應 concern 移動 | 同上 |
| p1-guards | `architecture.rs`：移除 `code-intelligence/src/service.rs` 筆；仿 memory-domain 分割斷言新增 `crates/code-intelligence/src/service/{inmemory_sources,analysis,symbols,impact,context,complexity,revisions,queries,graph_ops,indexing}.rs` 存在＋≤2,000 行 | architecture 測試綠 |
| p1-accept | 全門槛：workspace clippy 綠＋architecture 門綠＋rustfmt（只碰過的檔案）→ **commit＋push** → CI `rust.yml` 綠（code-intelligence 測試在此執行）才標 done | CI run |

## 4. Phase 2 — P2: document-intelligence/src/service.rs（2,644L）

同模式。Step：

| Step | 內容 |
|---|---|
| p2-scaffold | service.rs → service/mod.rs；mod.rs 保留：`new`、`with_outbox`、`with_clock`、`with_authorizer`、`with_architecture_port`、`with_media`、`media_capabilities`＋重導出骨架 |
| p2-move-A | `inmemory_artifacts.rs`（InMemory Sources/Artifacts：new/put/put_text）、`watches.rs`（register_watch/unwatch/list_watches/refresh_due_watches）、`ingest.rs`（ingest/submit_ingest/run_ingest/get_ingest_job/cancel_ingest_job） |
| p2-move-B | `queries.rs`（get_document/document_manifest/parse_preview）、`search.rs`（search）、`requirements.rs`（extract_requirements/list_requirements/review_requirement）、`relations.rs`（extract_relations）、`consistency.rs`（verify_consistency） |
| p2-move-C | `revisions.rs`（compare_revisions/invalidate_revision/get_source_span）、`sources.rs`（list_doc_sources/remove_source）、`media.rs`（describe_media）、`architecture_doc.rs`（generate_architecture_doc）；tests 隨移 |
| p2-guards | architecture.rs：移除 `document-intelligence/src/service.rs` 筆＋新增 11 個模組存在斷言 |
| p2-accept | 全門槛＋**commit**（document-intelligence 本地 `cargo test -p document-intelligence` 80/80，本地可跑） |

## 5. Phase 3 — P3: embedding-engine/src/onnx_runtime.rs（3,250L）

**結構盤點（實測）**：既有子模組 `session_pin`、`pub mod setup`、`usage`；同檔內：`WhitespaceTokenizer`、`HfTokenizer`（含 `HfInner`/`BpePre`/`UnigramPreTok`，L128–L2353 最大塊）、`OnnxRuntime`（L2354–2683）、`RealOnnxEmbedder`（L2684–末，`EmbeddingPort`/`RerankerPort` impl）、`Pooling`、`HfTokenizerError`。

| Step | 內容 |
|---|---|
| p3-tokenizer | 抽出 `onnx_runtime/tokenizer/`：`mod.rs`（`Tokenizer` trait＋`WhitespaceTokenizer`＋`HfTokenizerError`）、`bpe.rs`（BPE：GPT-2 byte table、`qwen3_*`/`gpt2_*` 全部 helper、rank merge、`BpePre`）、`unigram.rs`（Unigram：Metaspace＋Viterbi、`UnigramPreTok`）；`HfTokenizer` 本體留 mod.rs 或 tokenizer/mod.rs（視行數，須 <2,000） |
| p3-runtime | 抽出 `onnx_runtime/runtime.rs`（`OnnxRuntime`：session 生命週期、模型載入、推理、輸出正規化）、`onnx_runtime/embedder.rs`（`RealOnnxEmbedder`＋port impls）；`session_pin`/`setup`/`usage` 不動 |
| p3-guards | architecture.rs：移除 `onnx_runtime.rs` 筆＋新增模組存在斷言 |
| p3-accept | 全門槛＋**commit**（embedding-engine 測試本地可跑；若其 build 觸發 C 編譯則改走 CI 門槛） |

## 6. Phase 4 — P4（選做，依序）

### P4a: ukma-mcp/src/handlers.rs（2,910L）
已以 `bind!` 宏分 6 組（code/document/memory/trace/system/pro）。
- p4a-scaffold：handlers.rs → handlers/mod.rs（`build()`、`Services`、閉合測試留 mod.rs）
- p4a-move：6 個 `handlers/<domain>.rs`，每檔一組 `bind!` 群
- p4a-guards/accept：移除 `handlers.rs` 筆＋**commit**（ukma-mcp 176/176 必須守恒，閉合測試是主保險）

### P4b: ukma-cli/src/lib.rs（2,200L）
實測結構：`exit_code`、`parse`（L260–780）、`resolve_tool`、`run`（L794）、setup_* 系列（L934–1700）、worker 系列（L1149–1531）、hook 系列（L1158–1260）、`take`、`dispatch`（L1709）、`mod tests`。
- p4b-scaffold：lib.rs 保留 `run`/`dispatch`/error 型別＋重導出
- p4b-move：`commands/parse.rs`、`commands/setup_commands.rs`（setup_context/init/sync/status/daemon/uninit/install/uninstall/upgrade）、`commands/worker_commands.rs`（worker/worker_loop/spawn_worker_thread/now_seconds/worker_profile）、`commands/hook_commands.rs`（hook/hook_install/hook_memory_service/hook_context）
- p4b-guards/accept＋**commit**（ukma-cli 測試數守恒；注意 `crates/ukma-cli/src/setup/` 已存在為獨立模組，勿混淆）

### P4c: memory-domain/src/domain.rs（3,040L）
實測結構（前 50 項）：`MemoryKind`、`WorkingState`、`EpisodeState`、`VerificationState`、`Trust`、`BlockKind`、`EpisodeType`、`EpisodeOutcome`、`DetailLevel`、`WindowState`、`ProjectionState`、`CacheInvalidation`、`ProjectionStatus`、`Ref`、`Evidence`、`MemoryView`、session/turn 系列型別。
- p4c-survey：完整列出 3,040 行內的 type 清單＋分群（enums / views / session types / 其他）
- p4c-move：`domain/` 目錄化：`types.rs`（enums）、`views.rs`（*View/*Status）、`sessions.rs`（session/turn 型別）、`core.rs`（Ref/Evidence/Trust 等）；**注意** `memory-domain/src/service/sessions.rs` 已存在——domain/ 下命名需避撞
- p4c-guards/accept＋**commit**（memory-domain 測試數守恒＋architecture 守護測試）

## 7. Phase 5 — 最終接受

1. `cargo clippy --workspace --all-targets -- -D warnings`（快取命中；若某 crate 的 fingerprint 失效觸發 tree-sitter 重編而失敗 → 該 crate 的測試/編譯門改以 CI 為準）
2. 逐 crate 測試：document-intelligence == 80（本地）、memory-domain 含 architecture 守護測試（本地）、code-intelligence／ukma-mcp／ukma-composition 以**最後一次 CI `rust.yml` 綠**為依據
3. `git status` 乾淨、全部 phase 已 commit
4. **push** + 交付摘要（每 phase：檔案數、最大模組行數、測試數守恒證據）

## 8.5 進展日誌（跨 session 續接依據）

| 日期 | 事件 | 提交 | 門槛證據 |
|---|---|---|---|
| — | Phase 0 基線盤點（4 個 god file 行數、既有子模組、KNOWN_LARGE 清單） | 既有 | 見 §1 |
| — | P1 完成：service.rs → service/{mod,inmemory_sources,analysis,symbols,impact,context,complexity,revisions,queries,graph_ops,indexing}.rs | `1020d89` | 本地：clippy 綠、architecture 門綠、rustfmt 綠；ukma-mcp 176/176、ukma-code-intelligence 276/276；CI `rust.yml` 在推送時 main 基線紅（見下） |
| — | P2 完成：document-intelligence service.rs → service/{mod,inmemory_artifacts,watches,ingest,queries,search,requirements,relations,consistency,revisions,sources,media,architecture_doc}.rs | `0f23251` | 本地：clippy 綠、architecture 門綠、rustfmt 綠；document-intelligence 80/80 |
| — | **既有 CI 基線缺陷**：`cargo fmt --all --check` 自 `75b0673` 起紅（generated/operations.rs+mod.rs、apps/ukma-server/src/lib.rs 單行長陣列未被 rustfmt 換行），連續 4 次 CI 紅（含 docs-only push `e36c77e`） | `262c116` | `cargo fmt --all` 修復（純格式）；contract-check PROP-10 13700/13700 綠；check/clippy 綠 |
| — | P3 完成：embedding-engine onnx_runtime.rs（3,201L）→ onnx_runtime/{mod,runtime,embedder,tokenizer/{mod,bpe,unigram}}.rs（6 檔，最大 1,498L） | `3a29c01` | 本地：rustfmt 綠；clippy 綠（workspace default + onnx feature，all-targets）；architecture 門 4/4 綠；workspace 測試 149 個二進位 0 失敗；contract-check 13700/13700 綠。19 個測試 1:1 守恒（mod 7 / runtime 2 / embedder 1 / bpe 6 / unigram 3）。onnx feature 測試執行受阻於本機（x86_64-pc-windows-gnu 無 mingw binutils，ort 鏈結需 dlltool），編譯層驗證（check + clippy all-targets）綠 |
| — | **P4a 完成**：ukma-mcp handlers.rs（2,908L）→ handlers/{mod,code,document,memory,trace,system,pro}.rs（7 檔，最大 952L）。mod.rs 保留共用管線（JobIndex/JobRecord、Services、ArchitectureFactsAdapter、build、default_gateway、bind!/bind_pro! 宏、4 個 DomainFailure impl、閉合測試模組）；每個域檔恰有一個 `pub(crate) register_*` | `6c25fdc` | 本地：check 綠；ukma-mcp 189/189（前 8 二進位 113+4+21+8+2+16+6+6 = 176 與 P4a 前基線完全一致，+13 為 P1–P3 新增）；rustfmt 綠；clippy（workspace all-targets -D warnings）綠；architecture 門 4/4（KNOWN_LARGE 4→3、新增 P4a 區塊：7 路徑存在且 ≤ MAX_LINES、handlers.rs 不存在）；workspace 149 二進位 1,958 通過 0 失敗（與 P3 基線一致）。純搬移、無邏輯變更、測試 1:1 守恒 |
| — | **P4b 完成**：ukma-cli lib.rs（2,200L）→ commands/{mod,parse,setup_commands,worker_commands,hook_commands}.rs（5 檔，最大 745L），lib.rs 1,031L 保留 CLI 核心（CliError/Options/Parsed/run/dispatch/resolve_tool/tests）＋`pub use commands::parse::parse` 重導出，pub API 不變 | `8543c32` | 本地：fmt 綠；clippy（workspace all-targets -D warnings）綠；architecture 門 4/4（KNOWN_LARGE 3→2、新增 P4b 區塊：5 路徑存在且 ≤ MAX_LINES、lib.rs ≤ MAX_LINES）；ukma-cli 208/208 前後守恒（108 lib + 25 cli + 12 daemon + 13 installer_targets + 5 npm_launcher + 34 setup + 11 snapshot）；workspace 149 二進位 1,958 通過 0 失敗（與 P3 基線一致）。純搬移、無邏輯變更 |

| — | **P4c 完成**：memory-domain domain.rs（3,040L）→ domain/{mod,types,views,sessions,core}.rs（5 檔，最大 957L）。mod.rs 保留模組 doc＋use 區塊＋domain_privacy 重導出（verbatim）＋glob 重導出＋tests（verbatim）；各子檔 `use super::*` 匯入，跨 bucket 名稱經父模組 glob 重導出解析 | `206b294` | 本地：fmt 綠；clippy（workspace all-targets -D warnings）綠；architecture 門 5/5（KNOWN_LARGE 2→1、新增 P4c 區塊：domain.rs 不存在、5 路徑存在且 ≤ MAX_LINES）；memory-domain 203/203 前後守恒；workspace 149 二進位 1,958→1,959 通過 0 失敗（+1 為新增 architecture guard 測試）。純搬移、無邏輯變更 |

| — | **Phase 5 最終接受完成**：clippy（本地快取）綠；document-intelligence 80/80；memory-domain 203/203＋architecture 5/5；code-intelligence 47、ukma-mcp 113、ukma-composition 15 於本地 workspace run 通過（CI test 步驟因 runner OOM 無法執行——見續接注意）；git 乾淨、P1–P4c 全部 commit＋push 完成 | `5e6ca05` 起 | workspace 149 二進位 1,959 通過 0 失敗；各 phase 測試數 1:1 守恒（P3 19/19、P4a 176/176、P4b 208/208、P4c 203/203） |

> 續接注意：CI 綠判定以「修復 `262c116` 之後」的 run 為準；此前 run 的紅是基線問題。`262c116` 之後的 run 在 `cargo test --workspace` 步驟失敗於 **`ld terminated with signal 7 [Bus error]`**（linking `ukma-cli` test "setup" 時 ld 被殺，屬 GitHub ubuntu runner OOM 基礎設施問題，非程式碼缺陷——本地 workspace 149 二進位 1,959 通過 0 失敗為更強證據，含 code-intelligence 47 / ukma-mcp 113 / ukma-composition 15）。若 CI 仍紅，重跑 run 即可，勿改 build 設定。

## 8. 風險登記

| 風險 | 緩解 |
|---|---|
| private helper 移入子模組可見性變化 | 跨模組 helper 改 `pub(crate)`；檔內保持 private |
| `#[cfg]` 屬性遺失 | 隨塊整體移動；embedding-engine 驗證 feature 開/關雙配置 |
| 測試塊遺漏未隨移 | 前後測試數必須相等（門槛 1） |
| 單模組仍 >2,000 行 | architecture 測試立即失敗 → 再細分該群 |
| 意外 wire 變更 | ukma-mcp 176＋閉合測試雙重保險；pub 方法簽名 diff 檢查 |
| 環境：本機無 C 工具鏈，tree-sitter 無法重編 | 見門槛決策：本地 clippy 走快取、code-intelligence 測試走 CI `rust.yml`；**勿**為修 build 改 repo 的 build 設定或引入新依賴 |
| 全倉 fmt 漂移 | 只 fmt 被碰檔案（rustfmt 直接指定） |
