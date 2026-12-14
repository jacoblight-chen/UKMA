# UKMA 知識管理統一實作計畫（KNOWLEDGE-UNIFICATION-PLAN）

> **狀態**：v1（2026-12-13）——P0 完成（MIG-01 PASS）；當前位置＝W-1.1
> **上游依據**：`knowledge-unification-architecture.md`（DRAFT v2，以下簡稱 **arch**）；權威規格：`docs/UKMA_v0.2.0_Full_Spec.md`（esp. §4.3 ledger 格式、§19.3 SCHEMA_CLOSED、§36 能力矩陣、§40.3 三維有效性、§43 release gates）
> **三大屬性**：
> - **可追蹤**：每個工作項（W-ID）標註 ADR／arch 章節／操作／crate；§11 提供 ADR→W-ID 反查矩陣（雙向）。
> - **可檢核**：每個 W-ID 有**驗收命令＋預期值**；「DONE」的唯一定義＝驗收命令通過（§13 三要素），不依賴主觀判斷。
> - **中斷可重新接續**：狀態表（§2）是狀態唯一來源（SSOT）；**中斷點＝最後 commit**；§12 恢復協議規定如何從任意中斷點重定位。

---

## 0. 使用說明

1. **執行單位＝W-ID**。每個 W-ID 一次 commit（訊息格式見 §13），一次 ledger 條目（spec §4.3 格式，`slice_id`＝W-ID）。
2. **狀態碼**：⬜ TODO｜🔵 IN_PROGRESS｜✅ DONE｜⛔ BLOCKED（須在 §14 登記 named deviation）｜⏸ DEFERRED（須註明延後條件）。
3. **執行順序**：依 §2 依賴 DAG 與各 phase 表內順序；同 phase 內可並行的任務表內標註「可並行」。
4. **數字紀律**：操作數／事件數／錯誤碼數一律以 `cargo run -p ukma-contract-check` 輸出為準（Appendix B），不手工維護數字。
5. **執行者閱讀順序**：§1（約束＋STOP）→ §2（概觀＋狀態表）→ 當前 phase 表 → 該 W-ID 行 → Appendix A 常數（寫 golden test 時查）。

---

## 1. 全局約束與 STOP 準則

### 1.1 硬性約束（任何 W-ID 不得違反）

| # | 約束 | 內容 | 來源 |
|---|---|---|---|
| C-1 | **D4** | `ukma://` 唯一 scheme；`viking://memory/x`→`INVALID_ARGUMENT` golden test 不改 | arch §0 |
| C-2 | **AGPL C-a** | 所有 port 依上游*行為*（docs／constants／golden）clean-room 重寫；上游代碼不進 UKMA 樹；copy-detection gate＋CI 掃描 vendor SDK import 維持 | arch §2.4、spec §4.4 |
| C-3 | **SCHEMA_CLOSED** | 新操作先契約（registry 15 欄位＋scope＋error＋event＋wire schema）＋ ADR 才實作；scope deny-by-default | arch §2.2 |
| C-4 | **INV-11** | synthesized edge 永不 `static_exact`；未接線 port 維持 `ModelUnavailable` 拒絕，不靜默降級 | arch §9 |
| C-5 | **INV-13** | 每 turn＝1 context＋1 LLM call；channels 以 adapter 掛 `ukma-bot`，不改核心 | arch §3.7 |
| C-6 | **§40.3** | historical validity / current applicability / index freshness 三維獨立；`stale` 僅 workflow 狀態 | spec §40.3 |
| C-7 | **U1–U10** | arch §2.1 十條整合不變量；每個 port 完成時以 golden test 斷言 | arch §2.1 |

### 1.2 STOP 準則（發生即停、報告、不靜默繼續）

| # | 條件 | 動作 |
|---|---|---|
| S-1 | P0 完成後 MIG-01 仍 FAIL | 停止全部 port 工作（「移植狀態」宣稱無依據） |
| S-2 | `ukma-contract-check` FAIL | 該 domain 不得開始新操作實作（C-3 契約優先） |
| S-3 | copy-detection／vendor SDK import 掃描命中 | 該 slice 暫停；§14 登記 AGPL 偏離（C-b 或撤回） |
| S-4 | registry 實際數與 gate 輸出／本計畫 Appendix B 不符 | 停止；以 gate 輸出為準對帳後更新 |
| S-5 | golden fixture 與上游 pin 行為差異**不在**該 slice ledger `intentional_breaking` 內 | 不強制放行；§14 登記偏離＋ADR 裁定 |
| S-6 | P7 基準顯著低於 OV 已發表數 | 不宣告達標；報告差距（誠實邊界，arch §9） |

### 1.3 基準 gate 表（每個 W-ID commit 前＋每個 phase 出口必驗）

| Gate | 命令 | 預期 | 驗收點 |
|---|---|---|---|
| fmt / clippy | `cargo fmt --all -- --check`；`cargo clippy --workspace --all-targets -- -D warnings` | clean | 每 W-ID commit 前 |
| workspace 測試 | `cargo test --workspace --all-targets` | 0 failed | 每 W-ID commit 前 |
| contract-check | `cargo run -p ukma-contract-check` | 0 failed | P0 出口、P1 出口、每 phase 出口 |
| codegen 再現性 | `python3 scripts/gen_contracts.py` → `cargo fmt --all` → `git diff --exit-code -- crates/ukma-contracts/src/generated contracts/mcp sdk/typescript` | diff 為空 | P1 出口（W-1.14） |
| port-parity | `cargo test -p ukma-integration --test port_parity` | PASS | 每 phase 出口 |
| MIG-01 | spec §43 gate（鎖定 SHA＋golden fixtures＋ledger 存在且格式合 spec §4.3；檢查法以 UKMA CI 為準） | PASS | P0 出口（W-0.8） |

---

## 2. 工作分解概觀（狀態表＝SSOT）

### 2.1 Phase 總表

| Phase | W-ID 範圍 | 任務數 | 新增操作（約） | 依賴 | 出口 gate（全綠才進下一 phase） |
|---|---|---|---|---|---|
| P0 治理修復 | W-0.1…W-0.8 | 8 | 0（2 事件修復＋1 記錄型 schema） | — | MIG-01 PASS；contract-check 0 failed；6 trace 事件 emit golden 全綠 |
| P1 契約批次 | W-1.1…W-1.14 | 14 | 全部 ~51（註冊） | P0 | `ukma-contract-check` 244→~295；codegen 再現性 diff 空；spec §43 DOC-01 值更新 |
| P2 Memory & Namespace | W-2.1…W-2.16 | 16 | 0（實作） | P1（P2/P3 可並行） | MAPI 矩陣擴展通過；L0/L1 golden 對照 OV 行為；U1–U10 斷言有 test |
| P3 Code Intelligence | W-3.1…W-3.22 | 22 | 0（實作） | P1（與 P2 並行） | tristream B3 ported list；synthesis parity gate（grammar 版本一致）；watcher 回歸測試 |
| P4 Retrieval & Skills | W-4.1…W-4.7 | 7 | 0（實作） | P2（SemanticProcessor 供 L0/L1 給 level 搜尋） | planner golden（0 個 query＝閒聊不檢索）；skill 生命周期測試 |
| P5 Compile & Gateway | W-5.1…W-5.10 | 10 | 0（實作） | P4（planner 供 gateway recall） | LoCoMo 記憶評估對照 OV 基準；gateway prompt-cache 保持測試 |
| P6 Surfaces | W-6.1…W-6.5 | 5 | 0（實作） | P2–P5 的操作 | 各 surface 驗收命令通過 |
| P7 驗收 | W-7.1…W-7.6 | 6 | 0（驗收） | P5、P6 | LoCoMo/tau2/RAG 達標；§36 矩陣 ~295 覆蓋 100%；U1–U10 全綠；§43 gate 全綠 |
| **合計** | | **88** | **~51（244→~295，±5，以 gate 輸出為準）** | | |

### 2.2 依賴 DAG

```mermaid
flowchart LR
  P0["P0 治理修復<br/>（ledger/pin/golden/traceability 接線）"]
  P1["P1 契約批次<br/>（ADR 採納＋全量契約＋SDK codegen）"]
  P2["P2 Memory & Namespace"]
  P3["P3 Code Intelligence"]
  P4["P4 Retrieval & Skills"]
  P5["P5 Compile & Gateway"]
  P6["P6 Surfaces"]
  P7["P7 驗收"]
  P0 --> P1
  P1 --> P2
  P1 --> P3
  P2 --> P4
  P4 --> P5
  P2 --> P6
  P3 --> P6
  P4 --> P6
  P5 --> P6
  P5 --> P7
  P6 --> P7
```

### 2.3 狀態總表（每次完成一個 W-ID 後，與該 W-ID 的 commit 同 commit 更新）

| Phase | 狀態 | 已完成/總數 | 最後完成 | 備註 |
|---|---|---|---|---|
| P0 | ✅ | 8/8 | 2026-12-13 | MIG-01 PASS；contract-check 0 failed；6 trace 事件 emit golden 全綠 |
| P1 | ✅ | 14/14 | W-1.14 | W-1.2 code(10)、W-1.3 traceability(4)、W-1.4 doc(2)、W-1.5 memory(7)、W-1.6 namespace(7)、W-1.7 skill(5)、W-1.8 mcp_tool(4)、W-1.9 gateway(4)、W-1.10 hooks(1)、W-1.11 system(1)、W-1.12 embedding（profile registry 擴充）、W-1.13 compile(2)、W-1.14 出口 gate 完成；累計 47 新操作，291 總操作；全 gate 綠 |
| P2 | ✅ | 16/16 | W-2.16 | W-2.1（CodeLink→TraceLink 投影：非 memory-domain 平行型＋TAPI-01 propose＋ValidityVector 回讀）、W-2.2（auto-invalidation→revalidation 閉環：4 觸發→stale→TAPI-12 佇列＋永不 auto-accept）、W-2.3（bi-temporal→ValidityVector：valid/transaction 兩軸＋不進 FSRS 計算）、W-2.4（DerivationProvenance 記錄型＋Media/Import alias deprecated 不刪）、W-2.5（SemanticProcessor：L0/L1 sidecar＋8 觸發＋freshness 三態＋OKF frontmatter 驗證）、W-2.6（memory_diff 審計 U3：兩階段 commit＋三觸發 auto-commit＋outbox 事件）、W-2.7（merge gate U9：僅同 identity＋永不 drop/weaken/generalize 事實）、W-2.8（recall policy U10：exact_identity 無 fallback／relevance 門檻＋caller 宣示禁止隱含混合）、W-2.9（remember 背景提交萃取）、W-2.10（session_auto_commit 三觸發策略引擎）、W-2.11（細粒度 ACL 三態＋bitmask＋scope 映射）、W-2.12（render_path_vars 未知變數命名拒決）、W-2.13（glob 語義補實）、W-2.14（rule_search 門檻 0.65 active-only）、W-2.15（bootstrap_inject 4000-token 預算＋SOUL 預算外＋5s timeout 回退）、W-2.16（design_verify GapReport 單一實作＋forward/reverse/both 檢視＋判定 propose 成 TraceLink） |
| P3 | ✅ | 22/22 | W-3.22 | W-3.1（framework synthesizers 6 批）、W-3.2（dfm/mybatis+SFC 8 語言）、W-3.3（affected_cross_tier）、W-3.4（U4 單一 watcher）、W-3.5（3 分析操作）、W-3.6（8 分析操作含 find_by_imports 補實）、W-3.7（3 git mining＋10 pro parity 驗證）、W-3.8（change_classify 4 段分類層）、W-3.9（dynamic-boundary 報告）、W-3.10（WAL valve checkpoint 硬化）、W-3.11（worker 回收＋parse 預算）、W-3.12（edge 唯一身分索引＋unresolved_refs 生命週期）、W-3.13（索引新鮮度機制：三態 新鮮／落後拒答／警告一次性）、W-3.14（success-shaped 錯誤整形：guidance 預設、isError 僅 path-refusal 類）、W-3.15（`graph_only` flag＋`run_tool` one-shot 確認既有＋補兩 acceptance golden）、W-3.16（embedding model stamping 機制：EMBED_TEXT_SCHEMA=3＋embed_text_id＋VectorLoad 四態＋Mismatched→背景重 embed＋20,000 checkpoint＋claim_project 唯一破壞性路徑）、W-3.17（`full_body` 2048 邊界＋`split_identifiers` 兩態：無分隔符→camelCase split、有 `_`/`-`→僅按分隔符切）、W-3.18（記憶體壓力降級：`GateDecision` 四態＋`gate_decision` precedence（avail==0→`ProceedDetectionFailed` 優於 skip 旁路）＋1536MiB 以下半 batch（clamped ≥1））、W-3.19（多工核 LRU 8 工核／10min 間置＋O_EXCL writer lock 硬化（雘写者拒沒＋PPID watchdog→Stale＋challenge/identity 雘證明 handover）＋read-only fallback 降級氾定）、W-3.20（grammar 版本 parity gate CI 弱制（verifyContract 對等：pin 版本、NodeKind/EdgeKind 表 byte-equal、破表即 FAIL）＋引擎 capability 協商（kernel 價僷、WASM fallback、不支持言語誤实拒答）＋per-file 透明 fallback（四失敗模式全→WASM））、W-3.21（U6 單一不可信輸入 gate：INJECTION_NEEDLES 對等、三來源（docs/MCP/skill）同 gate、needle 命中→命名拒決、path refusal/require_read_only 兩面＋chunk id FNV-1a 64 跨 release 穩定）、W-3.22（generate_architecture_doc 接線 ArchitectureFactsPort←code graph：接線態 markdown golden、未接線態 ModelUnavailable（C-4 不靜默降級）、code graph 不可用→傳播真實錯誤） |
| P4 | ✅ | 7/7 | W-4.7 | W-4.1（LLM intent planner：30,000 char summary＋最近 5 訊息→JSON，上界 3、0 query＝閒聊不檢索、fail-closed 回原文）、W-4.2（find QUICK 入口：min_score 預設 0.35、單 query 不遞迴）、W-4.3（level 約束 L0/L1/L2 分層搜尋層隔離＋metadata filter 對齊）、W-4.4（planner 輸入側 query_expansion/dedup_turns/rewrite 三操作）、W-4.5（skill domain 生命周期 TC2：add_skill 唯一變更入口＋四來源＋channel 11 enum/9 registered）、W-4.6（MCP tool registry：revision/input_revision sha256＋五步 invoke 順序（憑證在 access 檢查後）＋read-only 拒決＋60s 不重試）、W-4.7（TC2-federation 僅設計：impact cross_project 維持 ModelUnavailable 誠實拒決，C-4 不靜默降級） |
| P5 | ✅ | 10/10 | W-5.10 | W-5.1（compile LLM 層：四輸出形態 Wiki/KG/Daily Report/Distillation＋output_format wiki|files＋DSL AST 白名單外→命名拒決＋max 8000 chars＋hash-conditional 寫 C4＋驗證狀態標記）、W-5.2（compile_memory_consolidate 就地模式：in-process 不走 bot 無 QueueFS 重投＋dedup/merge/split/compact→九階段＋memory_diff 審計 W-2.6＋merge gate W-2.7＋INV-13 維持）、W-5.3（gateway 完整循環：11 步 exact 順序 golden＋18 操作 wire 不變回歸）、W-5.4（Replay prompt-cache：逐字 anchor 重附／upstream_changed strip thinking 兩態）、W-5.5（compact 觸發：≥threshold×window 邊界＋60s backoff＋DEFAULT_WINDOW 1,000,000/threshold 0.9/MEDIA_TOKENS 1600）、W-5.6（Recall 門檻＋預算：四態 golden＋budget=min(max,session_max−used)＋per-type 配額 10/10/3/0）、W-5.7（SSE streaming 升級：中斷重連＋Last-Event-ID 重續＋client SDK 版本化＋18 操作 wire 不變）、W-5.8（新對話注入 4k 預算：W-2.15 常數＋注入點＝新對話首 turn＋SOUL out-of-budget）、W-5.9（agent log ingestion 8 host：兩 cursor 語義 byte-offset／(time,id) read-only＋DEFAULT_READ_LIMIT 100／256KiB＋5 lifecycle 點＋授權鏈拒決）、W-5.10（hooks installer 20 targets：superset 聲明＋重複安裝冪等） |
| P6 | ✅ | 5/5 | W-6.5 | W-6.1（Web Studio 12 頁擴充：路由註冊表＋每頁 pin 到既有操作）、W-6.2（VS Code CodeLens callers/tests/complexity＋Symbols/Memories 視圖 pin 既有操作）、W-6.3（JetBrains parity：Code Vision／graph panel→analyze_impact／一鍵 MCP 註冊）、W-6.4（GitHub Action PR review：flag→code.pr_context→CI marker 更新＝W-3.8 change_classify 三段順序）、W-6.5（選項）bot channels：9 registered＋feature-gated 非預設＋INV-13 斷言（每 turn＝1 context＋1 LLM call） |
| P7 | ✅ | 6/6 | W-7.6 | W-7.1（LoCoMo 六階段管線＋三框架記錄基準＋每框架 gap，誠實邊界：需 LLM provider＋LoCoMo dataset）、W-7.2（tau2 Retail/Airline 記錄基準＋隔離槽 port 1933+N/18790+N/1944+N＋預設參數 200/2/8/1＋exact_identity recall）、W-7.3（RAG 三資料集五指標集＋all/del 遞迴刪除 viking://resources danger 確認流程）、W-7.4（契約閉合十 gate registry＋verifier 映射＋矩陣 0 缺項＋closure 判詞）、W-7.5（U1–U10 不變量 registry＋已建立 11 slice 閉集＋完整性檢查）、W-7.6（§43 十 release gate＋四 release evidence 工件＋release gate 判詞，誠實邊界：sbom.signature.json 以 repo 外 Ed25519 key 產出） |

---

## 3. P0 治理修復（W-0.1…W-0.8）

> 出口 gate：§1.3 之 MIG-01 PASS＋contract-check 0 failed＋W-0.7 golden 全綠。
> 上游 pin 與常數：Appendix A.1–A.4。

| W-ID | 任務 | ADR / arch | crate / 位置 | 驗收（命令 → 預期） | 狀態 |
|---|---|---|---|---|---|
| W-0.1 | 恢復 `docs/migration/`（`ledger/`、`upstream-baseline-report.md`、`legacy-python-retirement.md`——後兩者被 CI workflow 引用但缺失）；以 spec §4.3 格式補齊**既有** C1–C4 條目（B2 18/19、C2 4/6） | — / arch §1 缺口 6 | docs/migration/ | 目錄存在；既有 25 個 slice 條目齊備；`license.identified/notices_preserved` 欄位完整；yaml 可解析 | ✅ |
| W-0.2 | pin 三上游 SHA 並**對齊 pin 關係**：spec pin `590c2ca7dd7b37bd1d41caf45fac535b6522f969`（TS；`upstream-baseline.yml` 已用）vs tri-stream slice pin `2571b3d1…`（2026-12-12 實測）vs 2026-12-12 盤點 HEAD；codegraph-ai HEAD；OpenViking HEAD（0.3.22 基準，slice pin `1ba89eaf…`）；記錄於 ledger | ADR-INT-001 | contracts/testing/＋ledger | pin 關係（spec pin / slice pin / 盤點 HEAD）在 ledger 有 named 記錄；無未解釋落差 | ✅ |
| W-0.3 | 重建 golden fixtures 基線集：搜尋結果排序、L0/L1 形狀、compile 輸出形狀、session diff 審計形狀（對照 W-0.2 的 pin） | ADR-INT-001 | contracts/testing/ 或 crates/*/tests/ | fixture 集存在且由 pin SHA 產出可複現；`cargo test --workspace` 0 failed | ✅ |
| W-0.4 | `tristream.rs` ported list 更新（B2 18/19 剩 `TB2-resolution-engine`；C2 4/6 剩 `TC2-skills`、`TC2-federation`；本盤點記入 B3 基準） | — / arch §10.1 | code-intelligence/src/tristream.rs | list 與 W-0.1 ledger 一致；port-parity test PASS | ✅ |
| W-0.5 | `trace.link.stale` 事件**補註冊**（spec §36.2 必要清單、封閉 event registry 缺）：envelope＋payload schema（SCHEMA-02） | ADR-INT-011 / arch §3.10 | ukma-contracts（event registry） | contract-check 0 failed；registry 含 `trace.link.stale`（事件數 68→69，以 gate 輸出為準） | ✅ |
| W-0.6 | `TraceabilityService` 接 `OutboxPort`：emit 已註冊的 5 個 trace 事件（現況：in-memory BTreeMap 參考實作、crate 內 0 處 outbox） | ADR-INT-011 / arch §3.10 | traceability engine crate | 5 事件經 outbox 可讀取；現有 13 TAPI 操作行為不變（既有 test 全綠） | ✅ |
| W-0.7 | golden test：6 個 trace 事件 emit（5 個已註冊＋`trace.link.stale`；stale 由 `observe_endpoint` head 移動觸發；moved head 保持 stale＋診斷、reverted head 重驗證） | ADR-INT-011 | traceability engine tests | 6 事件 payload 形狀 golden 全綠；state 矩陣（19-transition）維持 | ✅ |
| W-0.8 | **MIG-01 → PASS**（鎖定 SHA＋golden fixtures＋ledger 完整） | ADR-INT-001 | 全 | §1.3 MIG-01 → PASS；§1.3 基準 gate 全綠 | ✅ |

**P0 完成判據**：W-0.1…W-0.8 全 ✅＋§1.3 出口 gate 全綠→§2.3 狀態表更新。

---

## 4. P1 契約批次（W-1.1…W-1.14）

> 契約優先（C-3）：本 phase 完成前，P2+ 的對應 domain 不得實作。每 domain 契約任務的驗收＝該 domain §6 行全部進 registry（15 欄位＋scope＋error 映射＋event 映射＋wire schema）且 contract-check 通過。
> 錯誤碼紀律：優先重用既有 53 封閉集合；確需新增須在 ledger 列名＋理由（不隱含擴充）。

| W-ID | 任務 | arch §6 行（操作清單） | 驗收 | 狀態 |
|---|---|---|---|---|
| W-1.1 | **ADR-INT-001…014 審查採納**（DRAFT v2→ADOPTED；含 D4/AGPL/SCHEMA_CLOSED 重新宣告確認） | arch §7 | 14 ADR 狀態欄更新；採納記錄進 ledger | ✅ |
| W-1.2 | code domain 契約 | `get_read_context`、`affected_cross_tier`、8 項分析（`analyze_complexity`/`find_hot_paths`/`find_dead_imports`/`find_by_signature`/`find_by_imports`/`find_entry_points`/`search_by_pattern`/`search_by_error`）、`dead_code`/`find_implementors`/`parameter_flow`、`change_classify`（＋`pr_context` 檢視）、`mining_history`/`mining_history_file`/`search_git_history`、`impact cross_project` 參數、`branch_rescan`、`index_adaptive_sync` flag | contract-check 通過；該域條目齊備 | ✅（10 新操作註冊＋wire＋schema＋fixture；剩 DOC-01 計數 ratchet 由 W-1.14 消解） |
| W-1.3 | traceability domain 契約 | `revalidation_policy_set`、`derivation_record`/`derivation_get`、`design_verify`；事件 `memory.derivation.recorded`（＋W-0.5 的 `trace.link.stale`）；`DerivationProvenance` 記錄型 schema（inputs/method/confidence/producer/source_hash/target_hash/produced_at） | contract-check 通過 | ✅（4 操作＋事件＋記錄型註冊；scope 用 `trace:approve`；剩 DOC-01 計數 ratchet） |
| W-1.4 | doc domain 契約 | `design_gaps`、`verify_design`（code 維度）、`generate_architecture_doc` 接線（port）；prompt-injection guard＋chunk id 穩定性（行為條目，非新操作） | contract-check 通過 | ✅（2 新操作 design_gaps/verify_design 註冊＋wire＋schema＋fixture；generate_architecture_doc 既有 DAPI-16，port 接線屬 P2；剩 DOC-01 計數 ratchet） |
| W-1.5 | memory domain 契約 | `memory_code_link`/`memory_code_unlink`（TraceLink 投影）、`memory_validity_set`、`memory_diff`、`recall_policy_set`、`merge_gate`、`remember`、`session_auto_commit_policy_set` | contract-check 通過 | ✅（7 新操作註冊＋wire＋schema＋fixture；memory_diff 既有；scope 用 memory:write/forget/review/manage/consolidate/session_manage；剩 DOC-01 計數 ratchet） |
| W-1.6 | namespace domain 契約 | `acl_get`/`acl_set`、`render_path_vars`、`glob`、`abstract_generate`/`abstract_status`、`bootstrap_inject` | contract-check 通過 | ✅（7 新操作註冊＋wire＋schema＋fixture；scope namespace:read/write；剩 DOC-01 計數 ratchet） |
| W-1.7 | skill domain 契約 | `skill_create`/`skill_update`/`skill_remove`/`skill_list`/`skill_read` | contract-check 通過 | ✅（5 新操作＋skill 域註冊＋wire＋schema＋fixture；新增 skill:read/skill:write scope；skill.read 用 SkillReadResult 避與既有 memory.skill_register 的 SkillView 撞名；剩 DOC-01 計數 ratchet） |
| W-1.8 | mcp_tool domain 契約 | `mcp_tool_register`/`mcp_tool_find`/`mcp_tool_invoke`/`mcp_tool_unregister` | contract-check 通過 | ✅（4 新操作＋mcp_tool 域註冊＋wire＋schema＋fixture；新增 mcp_tool:read/write/invoke scope；剩 DOC-01 計數 ratchet） |
| W-1.9 | gateway domain 契約 | `gateway_recall_policy_set`、`gateway_replay`、`gateway_save`、`gateway_compact`＋streaming 升級條目（既有 18 操作 wire 不變） | contract-check 通過 | ✅（4 新 gateway 操作註冊＋wire＋schema＋fixture；既有 18 操作 wire 不變；剩 DOC-01 計數 ratchet） |
| W-1.10 | hooks domain 契約 | `hook_ingest_source`（8 host adapter 註冊、兩種 cursor 基座） | contract-check 通過 | ✅（hooks 新域＋1 操作 hooks.ingest_source 註冊＋wire＋schema＋fixture；新增 hook:write scope；剩 DOC-01 計數 ratchet） |
| W-1.11 | system domain 契約 | `graph_only` flag、`run_tool` one-shot（**確認既有，缺則補**） | contract-check 通過 | ✅（run_tool 缺→補 1 操作 system.run_tool 註冊＋wire＋schema＋fixture；graph_only 為 flag（RunTool 欄位）；剩 DOC-01 計數 ratchet） |
| W-1.12 | embedding domain 契約 | profile registry 擴充（4 profile）＋`full_body`/`split_identifiers` flags（registry 擴充＋flag，非新操作） | contract-check 通過 | ✅ 2026-12-12 新增 `EmbeddingModelProfile` wire 型（registry 擴充）：4 個註冊 profile enum（uge-small 84d standalone / jina-code-v2 68d / granite-97m 84d·32K / static model2vec 56d）＋`dimensions`/`context_window`/`model`（model stamping）＋`flags.full_body`/`flags.split_identifiers`（皆預設 true）。非新操作，不增計數；SCHEMA-01/02/03、FIXTURES 全 PASS |
| W-1.13 | compile domain 契約 | `compile` LLM 層（skill 驅動輸出）、`compile_memory_consolidate`（就地模式） | contract-check 通過 | ✅ 2026-12-12 新增 `compile` domain（2 操作）：`compile.compile`（LLM 層 skill 驅動，map/shuffle/reduce/finalize 最佳努力；output_mode enum llm_wiki/knowledge_graph/daily_report/distillation；hash-conditional 寫維持；job_submit、JobStore）＋`compile.memory_consolidate`（就地模式；strategy enum merge_duplicates/fold_redundant/discard_stale；update、MetadataStore+VectorStore）。新 scope `compile:write`；4 wire 型；COMPILE-01/02。SCHEMA/FIXTURES 全 PASS |
| W-1.14 | SDK codegen＋DOC-01 更新＋出口 gate | — | codegen 再現性 diff 空；contract-check 244→~295（±5，Appendix B）；spec §43 DOC-01 值 244→實際數（spec 變更，ledger 記錄＋ADR-INT-003）；`implementation-status.yaml`／claim_level 更新（事件數 68 對齊 README/spec） | ✅ 2026-12-12 全 gate 綠：contract-check 0 失敗（21382 passed；DOC-01 期望值 244→291，spec §36.1 表＋§43 同步＋`expected_counts()` 同步，ADR-INT-003）；codegen 再現性兩趟 hash 相同（291 操作）；port_parity 6 passed；traceability-engine 23+18+3 全綠。事件數實際 70（event-registry）。`implementation-status.yaml`／claim_level 檔案不存在於工作區（named deviation，未捏造） |

**P1 完成判據**：W-1.1…W-1.14 全 ✅＋§1.3 contract-check/codegen/parity 出口 gate 全綠。

---

## 5. P2 Memory & Namespace（W-2.1…W-2.16）

> 出口 gate：MAPI 矩陣擴展通過；L0/L1 golden 對照 OV 行為；U1–U10 斷言有 test（本 phase 覆蓋 U1/U2/U3/U8/U9/U10）。
> 既有鏈基礎（勿重複建設，arch §3.10 註）：session→memory（`SessionCommitHook`＋`ExtractionRequest`＋`Procedure.source_episodes` 強制＋`ClaimProposal.source_episodes`＋`ImportProvenance` ADR-098）、agent→memory（`AgentHook`）、memory→memory（fold 鏈＋`SemanticFact.evidence.source_group`＋`PROMOTION_MIN_GROUPS=3`／`PROMOTION_MIN_CONFIDENCE=0.65`＋revision 鏈）、derived-doc（`MediaProvenance`/`MediaDescription` ADR-073）。

| W-ID | 任務 | ADR / arch | 關鍵常數 / 決策 | 驗收 | 狀態 |
|---|---|---|---|---|---|
| W-2.1 | CodeLink→`TraceLink` 投影（`memory_code_link`/`memory_code_unlink`；`Implements`/`References`＋`EndpointKind::Code`；`relevance`→`confidence`；`line_range`→evidence `source_ref`；**非** memory-domain 平行型） | 004 / §4.9、§3.3 | U1 單一 link 權限 | 既有 26 doc／53 memory 操作行為不變；新操作走 TAPI-01 propose 路徑；golden：memory 讀取回 `ValidityVector` 經 §20.2 契約（`staleness`/`verification_state`） | ✅ |
| W-2.2 | auto-invalidation→revalidation 閉環＋`revalidation_policy_set` | 004, 011 / §4.9 | 4 觸發→`observe_endpoint`（head 移動→Stale）→`trace.link.stale` 事件＋memory 域 review flag；policy 輸入 Deleted→Invalidate/1.0、SignatureChanged→Review/0.9；**永不 auto-accept**；源不可用保持 stale＋診斷；源回退則重驗證 | 4 觸發 golden；stale→TAPI-12 佇列→重驗證三態（moved 保持 stale、reverted 重驗證、源不可用 stale＋診斷）全綠 | ✅ |
| W-2.3 | bi-temporal→`ValidityVector`（`memory_validity_set`） | 004 / §4.9、§3.3 | valid time→`CurrentApplicability`＋asserted revision；transaction time→link 時間戳＋revision 鏈；provenance（commit_hash/version_tag）→asserted revision＋evidence_refs；**不進 FSRS 計算** | 點查詢 `was_valid_at(t)`/`was_current_at(t)` 對等 golden；FSRS 輸入不變斷言 | ✅ |
| W-2.4 | `DerivationProvenance` 記錄型＋`derivation_record`/`derivation_get`＋`memory.derivation.recorded` 事件；`MediaProvenance`（ADR-073）/`ImportProvenance`（ADR-098）標記 deprecated alias（不刪） | 011 / §4.10 | U8 單一 derivation 記錄；method∈extract/compile/derive/merge；OV experience_lineage（experience↔trajectory tag）→`DerivedFrom` links＋tag | 新事件 emit golden；舊型別讀取路徑回歸全綠；`DerivedFrom` link 必附該記錄型為 evidence | ✅ |
| W-2.5 | **SemanticProcessor**（`.abstract.md` L0／`.overview.md` L1 sidecar；`abstract_generate`/`abstract_status`） | 005 / §3.4 | 8 觸發事件；freshness：total≤32 或 force→REFRESH_NOW，否則 pending/total≥0.10→REFRESH_NOW 否則 MARK_PENDING；`deterministic_sample` stride `[(i*(n-1))//(limit-1)]`；embedding 文本＝body＋**僅 `directory` 欄位**；OKF frontmatter 驗證（複用 C4 驗證器）；sidecar＝ls 隱藏、read 可見 raw | 常數（Appendix A.3：30000/12000/60000/50/32/0.10/256/4000）golden；8 觸發×freshness 三態×取樣穩定性對照 OV pin | ✅ |
| W-2.6 | memory_diff 審計（U3）：兩階段 commit 語義＋事件（含 `skipped_operations`＋reason） | 011 / §4.13 | Phase 1 同步（persist intent＋raw、回 task id）；Phase 2 背景（`effective_window_context=128,000`、`summary_token_ratio=0.25`、`retained_token_ratio=0.05`）；auto-commit：`pending_token_threshold=150,000`、`message_count_threshold=100`、idle 86,400s；diff 讀取＝TAPI-10 快照檢視 | memory_diff.json 對等形狀 golden（operations{adds,updates,deletes}＋skipped＋reason）；事件經 outbox 可查 | ✅ |
| W-2.7 | merge gate（U9 invariants） | 014 / §4.14 | 合併僅同 identity；過大/混合 split；compact 僅重複措辭；**永不 drop/weaken/generalize 事實**；assertable：merge 前後 fact 集合不縮減、confidence 不降低 | golden：違反四態（drop/weaken/generalize/跨 identity）各被 gate 拒；合法 merge 通過 | ✅ |
| W-2.8 | recall policy（U10：`recall_policy_set`） | 014 / §4.14、§3.10 | `exact_identity`（task_signature 精確匹配、**無 fallback**——tau2 行為）/`relevance`（相似度＋門檻）；caller 宣示、禁止隱含混合；gateway 路由 | 雙態 golden：exact 不命中→空（無 fallback 結果）；relevance 門檻下→空 | ✅ |
| W-2.9 | `remember`（訊息直接提交萃取；自建 extraction session 並 commit，背景） | 010 / §3.3 | 背景執行、非阻斷 | 提交→背景 commit 完成→memory 可檢索；中斷重試冪等 | ✅ |
| W-2.10 | `session_auto_commit_policy_set`（策略引擎，非阻斷） | 010 / §3.3 | W-2.6 三觸發（tokens/messages/idle） | 三觸發各 golden；政策變更不影響进行中 session | ✅ |
| W-2.11 | 細粒度 ACL（`acl_get`/`acl_set`）＋`resources` 公開共享 scope 語義 | 002 / §3.4 | bitmask READ=1/WRITE=3/MANAGE=7；EffectiveAcl＝RESTRICTED→direct，否則 inherited∪direct；scope 映射表（arch §4.6）；D4 golden 不動 | ACL 三態（direct/inherited/effective）golden；`viking://` 仍 `INVALID_ARGUMENT` | ✅ |
| W-2.12 | `render_path_vars`（server 端 API 執行時渲染，讀取面） | 002 / §3.4 | 未知變數→命名拒決（非靜默） | 渲染成功/未知變數拒決/循環引用拒決 golden | ✅ |
| W-2.13 | `glob`（`system.namespace_glob`；確認缺則補） | — / §3.4 | — | glob 語義 golden（與既有 `system.namespace_grep` 對照） | ✅ |
| W-2.14 | `rule_search`（active rules 召回，threshold 可配，預設 0.65） | — / §3.5 | 門檻 0.65；active-only | 門檻上/下界 golden | ✅ |
| W-2.15 | `bootstrap_inject`（AGENTS/SOUL/TOOLS/IDENTITY 靜態注入集） | 009 / §3.7 | 4000-token 預算＝profile＋skill catalog＋memory catalog；**SOUL 整篇附加、預算外**；`soul.md` 讀取 5s timeout 回退本地 | 注入塊形狀 golden（含/不含 SOUL 兩態）；timeout 回退 golden | ✅ |
| W-2.16 | `design_verify`（GapReport＋coverage 單一實作；`design_gaps`＝`missing_implementation` 桶讀取；`verify_design` code 維度＝forward/reverse/both 檢視） | 011 / §4.11 | 不新增平行操作；forward＝doc chunk 識別子→graph 節點→link 存在且 `Applicable`；reverse＝public 符號是否被 doc 涵蓋；判定**propose 成 `TraceLink`**（SPECIFIES/REFERENCES＋Document→Code；evidence＝chunk id＋confidence） | 三態（forward/reverse/both）golden；判定結果可在 TAPI 覆蓋/重驗證/審計；TAPI-07 授權分母＋`unknown` 不算 covered＋零分母→`None` 維持 | ✅ |

**P2 完成判據**：W-2.1…W-2.16 全 ✅＋§1.3 出口 gate 全綠。

---

## 6. P3 Code Intelligence（W-3.1…W-3.22）

> 出口 gate：tristream B3 ported list；synthesis parity gate（grammar 版本一致性）；watcher 回歸測試。
> 可並行組：（W-3.1/W-3.2）與（W-3.3…W-3.22 中彼此無依賴者）可並行；W-3.20 的 CI gate 需在 W-3.1 首批前就位。

| W-ID | 任務 | ADR / arch | 關鍵常數 / 決策 | 驗收 | 狀態 |
|---|---|---|---|---|---|
| W-3.1 | **framework synthesizers 擴充**（B2 僅 tauri/expo-router → 36 resolvers＋~49 synth passes；**最大單項**；router 類優先分批） | 007, 013 / §3.1 | 成本排序（`SYNTH_PASS_COST_HINT` 對等）；batched kernel sweep（tierEdges/tauriEdges/testRequestEdges/mybatisEdges/cFnPtrEdges 對等）；每批獨立 parity gate 可增量發布 | 每批：golden fixture 對照 TS pin（edge 集合＋級別標籤）；INV-11 斷言（synthesized 永不 `static_exact`）；B3 ported list 更新 | ✅ 批次 1–10 完成（55 passes：1–7 共 34 passes（批次 5 基礎＋celery/spring-bean/mediatr/sidekiq/erlang-event/laravel-event/goframe/gin/go-func-field/go-grpc＋pascal-form/flutter-build/arkui-state/arkui-emitter/arkui-route/cpp-override/kotlin-expect-actual/iface-override）；批次 8 router 首批 9 passes：express/elysia/nestjs/nuxt/django/flask/fastapi/play/vapor；批次 9 router 續 7 passes：fastify/koa-router/next-api/sinatra/chi/echo/gin-routes；批次 10 router 續 5 passes：actix-web/rocket/laravel-routes/spring-mvc/phoenix-router）；每批 parity gate 全綠（289 lib tests） |
| W-3.2 | SFC 模板語言 8（vue/svelte/astro/razor/liquid/cfml/dfm/mybatis：script fold＋template regex scan 對等） | 007 / §3.1 | dfm/mybatis 走 bespoke extractor 路線（registry 同 liquid）；sfc synthesizer 8 語言共用、edge id＝語言 tag；INV-11（synthesized 永不 static_exact） | 每語言 golden 全綠（9 sfc tests＋4 dfm＋4 mybatis extractors）；306 lib tests＋5 architecture；fmt/clippy 無新碼警告 | ✅ 完成（dfm_extractor＋mybatis_extractor＋sfc.rs SfcTemplateSynthesizer 8 語言；306 lib tests 全綠） |
| W-3.3 | `affected_cross_tier`（client HTTP→server route 跨進程追蹤） | — / §3.1 | BFS depth 5；skipTiers 預設（wire 名 `tiers`）；DependsOn 邊 = Breaking | golden：跨 tier 命中/depth 截斷/skipTiers 排除（CAPI-41，tests/cross_tier.rs 8 項全綠；假 parser 單檔產出全圖以避 per-file id remap 丟邊） | ✅ |
| W-3.4 | **單一 watcher**（U4：檔案事件＋`.git/HEAD`＋git hooks 三源汇入 indexing-engine） | 012 / §4.3、§3.1 | 三級 debounce：≤2 檔 300ms／burst 窗 2000ms／>500 檔 full scan-diff 自癒；backoff ×2 上限 30s；HEAD watcher 2s（**長於**檔案 300ms——interactive rebase 重複寫 HEAD；worktree `.git` 解析）；hooks：post-commit/merge/checkout；worktree mismatch 偵測 | 三級 debounce 時序 golden（2 檔/burst/501 檔）；HEAD 連續寫 2s 內單次觸發；hook 三事件；branch 切換→差分重索引（indexing-engine RepoWatcher 9 項 golden 全綠；虛時鐘決定性） | ✅ |
| W-3.5 | 3 項新分析操作：`dead_code`、`find_implementors`（型別階層，MAX_DESCENDANTS 對等）、`parameter_flow` | — / §3.1 | `MAX_DESCENDANTS=1000`／`FLOW_MAX_DEPTH=5`／`FLOW_MAX_NODES=1000`（值文件化於 `advanced.rs`）；dead 判定＝use-family（`calls`/`references`/`implements`）入邊數 0，`main` 依定義排除，import 邊不算 use；`parameter_flow` 誠實呼叫鏈模型（index 無參數級資料），未知符號回空流（CAPI-44 無 `NOT_FOUND`） | 各 golden 全綠（tests/advanced_ops.rs 10 項：dead 判定/`main` 排除/kind filter/dead vs live import；階層轉態/1000 上限/未知 NotFound；前向/後向跨呼叫流/未知空流/空參 InvalidArgument）；gap_closure CAPI-14/28 轉態升級後維持全綠；306 lib tests | ✅ 完成（`service/advanced.rs`＋domain 7 型＋MCP bind；CAPI-43/44/28） |
| W-3.6 | 8 項分析操作（`analyze_complexity`/`find_hot_paths`/`find_dead_imports`/`find_by_signature`/`find_by_imports`/`find_entry_points`/`search_by_pattern`/`search_by_error`） | — / §3.1 | 對照 AI tools 行為 | 每操作 golden 對照 AI pin | ✅ 7 操作 5 案例 golden 於 parity_matrix.rs（analyze_complexity/find_hot_paths/find_dead_imports/find_by_signature/find_entry_points/search_by_pattern/search_by_error 各 5 案例；find_importers 3 案例於 gap_closure.rs）；**find_by_imports (CAPI-42) 原為註冊/合約完成但無 service fn/未 bind/無 golden** — 已補實（ImportSource 領域 + impact.rs `find_by_imports`：`import_path` contains 匹配、source 符號 path=file、evidence id 解析 line、`(file, import_path, line)` 去重、`(file, imported, line)` 排序、limit unwrap_or(50).clamp(1, MAX_LIMIT)、空白 imported→INVALID_ARGUMENT(field imported)、未知目標→空 page 無 NOT_FOUND）+ MCP bind + 4 golden 於 advanced_ops.rs（ImportSourcesParser）；306 lib + 14 advanced_ops + 30 gap_closure + 66 parity_matrix 全綠；gateway_matrix 已移除 find_by_imports 未 dispatch 清單 |
| W-3.7 | 3 項 git mining（`mining_history` 全倉／`mining_history_file` 單檔／`search_git_history` 查詢）＋10 個 pro 工具 parity 驗證 | — / §3.1、§1 缺口 7 | code 查詢檢視（code:read read_only；commit 歷史→SM/EM 萃取管道屬 memory 層，源端口僅暴露 per-revision 檔案內容，commit metadata 誠實報 `None`）；U1 下 session→memory 來源經 Traceability 記錄 | 3 操作 14 golden（tests/mining_ops.rs）；pro 3 mining 工具已 bind（pro_parity 3 passed，缺項才補——無缺項）；PENDING 集縮 3 | ✅（mining.rs＋`SourceSnapshotPort::list_revisions`＋MCP bind；誠實邊界：line-count／line-text 信號，commit metadata 為 `None`） |
| W-3.8 | `change_classify`＋`pr_context` 檢視（§4.12 變更分類層）＋CI marker comment 更新 op | — / §4.12、§3.10 | 4 段：base ref 解析（含 CI detached-HEAD `origin/ref` fallback）→`--numstat`→`-U0` hunk 解析→per-function 分類（unchanged/signature_changed/body_changed）；caller 僅算**真實 `Calls` edge**（排除 `Contains`）；**signature 變動才驅動風險**；test-caller 偵測；分類結果→TAPI-08 changed-endpoint 輸入 | 4 段 pipeline golden（含 detached-HEAD）；三態分類；僅 signature 變動觸發風險；marker 更新冪等 | ✅（classify.rs 4 段＋MCP bind；誠實邊界：`Renamed` 不發出、CI marker/comment 未在 291 op registry 註冊→不作 op，冪等以分類結果 byte-identical 保障） |
| W-3.9 | dynamic-boundary 報告（U5：「此 dispatch 無法收斂」誠實列出＋per-synthesizer 領土註解） | 013 / §3.1 | 與 INV-11 互補（級別標籤回答「這是合成的」，本報告回答「哪些是有意不做的」） | 未收斂邊界報告形狀 golden；不偽裝 `static_exact` | ✅（boundary.rs 報告＋trait territory/unconverged 註解；誠實邊界：registry 無 synth/boundary op（SCHEMA_CLOSED）→ synthesis 層 API、不作 op） |
| W-3.10 | WAL valve（U7：storage adapter 層 checkpoint 硬化） | — / §3.1 | 256MB soft／2× hard 背壓／fail-closed abort／64MB at-rest trim（基準：45s vs 19+ min） | 背壓三態 golden（soft 限流/hard 背壓/fail-closed）；trim 後 at-rest 大小 | ✅（wal_valve.rs 純策略＋三態狀態機＋fail-closed＋SqliteStore `checkpoint_and_trim`；誠實邊界：registry 無 checkpoint/WAL op（SCHEMA_CLOSED）→ storage adapter 層功能、不作 op；VACUUM 後接 TRUNCATE checkpoint 使 on-disk 影像真正縮小） |
| W-3.11 | worker 回收＋parse 預算 | — / §3.1 | 每 250 檔回收 worker（WASM 線性記憶體只增）；per-file parse timeout＋預算；協作 yield | 回收週期 golden；timeout 中斷→per-file 透明 fallback（非整批失敗） | ✅（parse_budget.rs 純狀態機：回收週期＋per-file timeout/成本預算＋協作 yield；build_revision/index_files per-file 透明 fallback（PARSE_FAILED/TIMEOUT/BUDGET 診斷＋skip，非整批失敗）；誠實邊界：worker 運行時在 P8 落地、registry 無 parse-budget op（SCHEMA_CLOSED）→ service 層策略、不作 op；全 fallback 仍 fail（非靜默空 index）） |
| W-3.12 | edge 唯一身分索引＋unresolved_refs 生命週期 | — / §3.1 | (source,target,kind,line,col) 唯一——兩遍不 mint 重複 edge；pending→resolved/failed＋name_tail 重試 | 兩遍掃描不重複 golden；三態生命週期＋重試 | ✅（edge_identity.rs：EdgeIdentity 唯一身分索引（兩遍不 mint 重複、line/col 區分不同 site）＋UnresolvedRefLifecycle 三態＋name_tail 重試；resolve_with_lifecycle 於 resolution 層接線；誠實邊界：CodeEdge 無 line/col→stored 路徑不可 positional dedup（SCHEMA_CLOSED 不許 schema 變更）、registry 無 op→service 層功能） |
| W-3.13 | 索引新鮮度機制 | — / §3.1 | index-version 一次性警告；答案附 `index_generation`/`staleness`（與 §20.2 讀取契約同形）；catch-up gate（落後時拒絕答新問題） | 三態 golden（新鮮/落後拒答/警告一次性） | ✅（index_freshness.rs：FreshnessState 新鮮/落後（stale flag＋required_generation 不一致）＋lag 世代差；Gate catch-up gate（落後拒答新問題）；warn_once 一次性 per-version 警告；FreshnessReport 與 §20.2 讀取契約同形（index_generation＋lag/staleness）；接線 CodeIntelligenceService.index_freshness_report；誠實邊界：registry 無 freshness op（SCHEMA_CLOSED）→service 層 policy，不改既有 check_fresh 硬拒答行為） |
| W-3.14 | success-shaped 錯誤整形（MCP surface） | — / §3.1 | 能力缺失（NotIndexed/WSL 等）→guidance 回應（**非 isError**）；`isError` 僅 `PathRefusalError` | 兩態 golden（guidance vs isError） | ✅（error_shape.rs：closed union 兩態整形——guidance 預設（isError false＋what-to-do 行，`&'static` 無動態文字）、isError 僅 path-refusal 類＝POLICY_DENIED（closed union 無字面 PathRefusalError）；未知 code 永不升級為 tool error；stdio tools/call error arm 接線；誠實邊界：registry 無 error-shaping op（SCHEMA_CLOSED）→surface 層 policy；兩態 golden（error_shape_ops 3 項）＋2 個舊 stdio golden 改寫為新 surface 契約） |
| W-3.15 | `graph_only` flag＋`run_tool` one-shot（確認既有，缺則補） | — / §3.1 | — | flag 跳過 embedding 斷言；one-shot CI 模式可重複執行 | ✅（確認既有：`graph_only`＝`system.run_tool` request 欄位＋`SearchPolicy`/`HybridIndex`（flag 下僅 keyword 通道）；`run_tool` one-shot＝CLI `--run-tool`/`--tool-args` 路徑＋W-1.11 註冊的 `system.run_tool` op。補兩 acceptance golden：A `graph_only` 跳過 query embedding 斷言（counting port：corpus build 時 embed `len` 次、`graph_only` rank 時不再 embed；control embed `len+1`）；B one-shot CI 可重複（index-free `system.capabilities` 重跑 byte-identical＋indexed `find_symbols` 重跑仍命中、content-addressed 同 revision）） |
| W-3.16 | embedding profile 擴充＋model stamping | 006 / §3.9 | 4 profile：bge-small 384d/512tok（預設）、jina-code-v2 768d/8192tok、granite-97m 384d/32768tok（Cls pooling）、static model2vec 256d（~100× 快）；`EMBED_TEXT_SCHEMA=3`；`embed_text_id="{schema}-model={model}-body={on|off}-split={on|off}"`；VectorLoad 四態；**Mismatched→背景重 embed**（live `--watch` 佔 slug 則拒絕）；checkpoint 每 20,000；`claim_project` 唯一破壞性路徑 | 四態 golden；stamp 三參任一變動→背景重 embed 觸發；20,000 checkpoint 恢復 | ✅ `embedding-engine::stamp` 新增：`EMBED_TEXT_SCHEMA=3`＋`EmbedStamp`/`embed_text_id`＋`VectorLoad` 四態（Loaded/Absent/Mismatched/Unreadable）＋Mismatched→背景重 embed（`--watch` 佔 slug→`RefusedWatchHeld`）＋20,000 checkpoint 恢復＋`claim_project` 唯一破壞性路徑。4 profile 註冊為 W-1.12 既有；本 slice 補 model-stamping 機制（model-agnostic，不新增操作） |
| W-3.17 | `full_body`（預設 true）＋`split_identifiers` | 006 / §3.9 | `FULL_BODY_MAX_CHARS=2048`（~40–50 行）；split 僅在 trim 後**無** `_`/`-` 剩餘時（`getUserById`→"get user by id"） | 邊界（2048 上/下）golden；split 有/無分隔符兩態 | ✅ `embedding-engine::embed_text` 新增：`FULL_BODY_MAX_CHARS=2048`＋`bound_full_body`（char 邊界截斷，已接至 `full_body` corpus 路徑）＋`split_identifier` 兩態（無分隔符→camelCase split；有 `_`/`-`→僅按分隔符切、parts 不再 camelCase split） |
| W-3.18 | 記憶體壓力降級 | 006 / §3.9 | `MODEL_MIN_FREE_BYTES=1.5GB`；avail==0→`ProceedDetectionFailed`；<1.5GB→graph-only；`CODEGRAPH_SKIP_MEMORY_CHECK` 旁路；`EMBED_LOW_MEM_MB=1536` 以下半 batch | 四態 golden（正常/0/不足/旁路） | ✅ `embedding-engine::mem_gate` 新增：`GateDecision` 四態＋`gate_decision(avail, skip)`（precedence：avail==0→`ProceedDetectionFailed`（優於 skip 旁路）；skip 或 ≥1.5GB→`WithModel`（`halve_batch`＝avail<1536MiB）；0<avail<1.5GB→`GraphOnly`）＋`embed_batch_size`（半 batch、clamped ≥1）；誠實邊界：既有 `~1.5GB` gate（crate root）＋兩態 `BackendMode` wire 型 untouched，四態為其上的 pure decision（SCHEMA_CLOSED 不新增 op） |
| W-3.19 | 多專案 LRU＋lock 硬化＋read-only fallback | 012 / §3.1 | LRU 8 專案、10min 閒置；O_EXCL lock＋writer 交接＋challenge/identity 證明；PPID watchdog 對等；read-only fallback engine | 超 8 專案淘汰 golden；雙寫者拒決；read-only 降級 | ✅ `ukma-cli::setup::daemon_lru` 新增：`ProjectLru`（MAX_CACHED_PROJECTS=8、PROJECT_IDLE_SECS=600；touch/get 刷新 recency；tick 先 idle 淘沒、再 capacity 自 coldest 淘沒）＋`WriterLock`（O_EXCL `try_acquire` 雘写者拒沒（含對 stale lock）；`watchdog`（PPID 對等）→Stale；`handover` 唯從 Stale 並 challenge＋identity 雘證明）＋`EngineMode`/`fallback_decision`（lock 拒沒或 writer busy→read-only 降級）；誠实邊界：元有 per-project daemon（handle file＋listener-bind lock、30min idle、stale-handle 清理）＋`watch_loop` untouched，多工核 policy 為其上的 pure 標全（SCHEMA_CLOSED 不新增 op） |
| W-3.20 | grammar 版本 parity gate（CI 強制）＋引擎 capability 協商＋per-file 透明 fallback | 013 / §3.1 | pin grammar 版本＋NodeKind/EdgeKind 表 byte-equal 斷言（`verifyContract` 對等）；kernel↔WASM 路由；**所有失敗模式→wasm fallback**（defer/timeout memo、error-tree 政策、UTF-16 重解析）；per-file 透明（非整批靜默降級） | CI gate 破表即 FAIL；四失敗模式 fallback golden | ✅ `code-intelligence::extract_gate` 新增：`verify_contract` parity gate（PINNED_GRAMMAR_VERSION、PINNED_NODE_KIND_TABLE/EDGE_KIND_TABLE byte-equal goldens、precedence version→NodeKind→EdgeKind、`gate_passes` 唯 Pinned 通過（破表即 FAIL））＋capability 協商（kernel 價僷、WASM fallback、不支持言語誤实拒答）＋per-file 透明 fallback（四失敗模式 defer/timeout、error-tree、UTF-16 reparse 全→WASM，per file、batch 續繋、非 silent）；誠实邊界：W-3.11 ParseBudget 与 UnportedParser untouched，漢机双引擎運行時 P8（SCHEMA_CLOSED 不新增 op） |
| W-3.21 | docs 攝取 prompt-injection guard（U6）＋chunk id 穩定性 | 011 / §3.2 | `INJECTION_NEEDLES` 對等（「ignore previous instructions」等）；不可信文本（docs/MCP 回應/skill 內容）過同一 gate；chunk id `doc-{FNV-1a(source_file):016x}-{counter:04}`（跨 release 穩定） | needle 命中→命名拒決 golden（U6 三來源同 gate）；chunk id 跨版本穩定性 golden | ✅ |
| W-3.22 | `generate_architecture_doc` 接線 `ArchitectureFactsPort`←code graph 事實 | — / §3.2 | **port 未接線時維持 `ModelUnavailable` 拒絕，不靜默降級**（C-4） | 接線/未接線兩態 golden | ✅ |

**P3 完成判據**：W-3.1…W-3.22 全 ✅＋§1.3 出口 gate 全綠（含 W-3.20 的 CI parity gate）。

---

## 7. P4 Retrieval & Skills（W-4.1…W-4.7）

> 出口 gate：planner golden（0 個 query＝閒聊不檢索）；skill 生命周期測試。

| W-ID | 任務 | ADR / arch | 關鍵常數 / 決策 | 驗收 | 替代既有 | 狀態 |
|---|---|---|---|---|---|---|
| W-4.1 | **LLM intent planner**（替代 `IntentExpander` 鉗位） | — / §3.5 | 輸入：壓縮 summary（≤30,000 chars）＋最近 5 訊息；輸出 JSON `{reasoning, queries:[{query, context_type, intent, priority 1–5 預設 3}]}`；**MAX_PLANNED_QUERIES=3（代碼上界；arch 文檔「0–5」過時）**；0 個＝閒聊不檢索；**fail-closed 回原文** | 三態 golden（多 query/0 query/解析失敗→原文）；上界 3 強制 | C3 `IntentExpander` 鉗位（保留為 fallback） | ✅ |
| W-4.2 | `find` 快捷入口：min_score 預設 0.35＋QUICK 單 query | — / §3.5 | 預設 0.35；不遞迴導航 | 預設/自訂門檻 golden | — | ✅ |
| W-4.3 | level 約束（L0/L1/L2 分層搜尋）＋metadata filter 對齊 | — / §3.5 | target 目錄＋context type＋權限＋metadata＋level；**依賴 W-2.5 的 L0/L1** | 三層分層 golden（層隔離：L0 查詢不回落 L2） | — | ✅ |
| W-4.4 | `query_expansion` / `dedup_turns` / `rewrite`（planner 輸入側） | — / §3.5 | — | 三操作 golden | — | ✅ |
| W-4.5 | **skill domain 生命周期（TC2）**：5 操作＋`add_skill` 唯一變更入口＋SKILL.md＋scripts/＋L0/L1 sidecar | 008 / §3.6 | `add_skill` 來源：data / git URL / GitHub tree URL / local（一次簽名 temp_upload）；agent 共享＝skill 共享 domain；channel 11 enum / 9 registered 對齊 | 生命周期 CRUD golden；`add_skill` 四來源；**僅 `add_skill` 可改 skill**（其餘路徑拒決）；TC2-skills 轉 ported | C2 缺口 1 | ✅ |
| W-4.6 | **MCP tool registry**（`mcp_tool_register`/`find`/`invoke`/`unregister`；新 component `mcp-tool-registry`） | — / §3.6 | find 語義 level=[2]；`revision=sha256(整 tool)`、`input_revision=sha256({name, inputSchema})`；invoke 順序：inputSchema 驗證→resource-access 檢查→**server-side 憑證解析**；`require_read_only` 拒破壞性 tool；**60s 不重試** | 五步 invoke 順序 golden（憑證在 access 檢查後）；revision 變動→重新 find；read-only 拒決 | — | ✅ |
| W-4.7 | TC2-federation：**僅設計**（不實作；federation 另案；`impact cross_project` 參數維持 `ModelUnavailable` 誠實拒決） | 001 / §10.1 | 登記為 named deviation（§14） | 拒決形狀 golden（不靜默降級，C-4） | C2 缺口 2 | ✅ |

**P4 完成判據**：W-4.1…W-4.7 全 ✅＋§1.3 出口 gate 全綠。

---

## 8. P5 Compile & Gateway（W-5.1…W-5.10）

> 出口 gate：LoCoMo 記憶評估對照 OV 基準；gateway prompt-cache 保持測試。

| W-ID | 任務 | ADR / arch | 關鍵常數 / 決策 | 驗收 | 狀態 |
|---|---|---|---|---|---|
| W-5.1 | **compile LLM 層**（skill 驅動輸出） | — / §3.7 | Map→Shuffle→Reduce→Finalize；skill 決定輸出形態（Wiki/Knowledge Graph/Daily Report/Distillation）；DSL AST 白名單；max 8000 chars；`output_format wiki\|files`；**hash-conditional 寫維持**（C4）；最佳努力＋驗證狀態標記（spec §1.2 非目標） | 四輸出形態 golden（seed/固定模型快照）；hash 相同→不重寫；AST 白名單外→命名拒決 | ✅ |
| W-5.2 | `compile_memory_consolidate`（就地模式，`--skill memory` 對等） | — / §3.7 | in-process（**不走 bot**、無 QueueFS 重投）；dedup/merge/split/compact 映射到 consolidation 九階段；保留 memory_diff 審計（W-2.6）＋merge gate（W-2.7） | 就地合併 golden；audit 事件齊備；INV-13 維持 | ✅ |
| W-5.3 | **gateway 完整循環**（既有 18 操作 wire 不變） | 009 / §4.8 | **exact 順序**：Recognize→Replay→configure_tools→capture.open→compact→Recall→remind→assemble→Forward（failover）→tool loop→Save（turn 結束） | 順序 golden（事件序列斷言）；18 操作 wire 回歸 | ✅ |
| W-5.4 | Replay（prompt-cache 保護） | 009 / §3.7 | 先前注入的 decision text **逐字**在 anchor 重附；`upstream_changed` 則 strip thinking | 兩態 golden（未變→逐字；已變→strip） | ✅ |
| W-5.5 | compact 觸發條件 | 009 / §3.7 | `context_tokens≥threshold×window` 觸發；`DEFAULT_WINDOW=1,000,000`、threshold 0.9、`BACKOFF_SECONDS=60`、`MEDIA_TOKENS=1600` | 觸發/未觸發邊界 golden；backoff 時序 | ✅ |
| W-5.6 | Recall 門檻＋預算 | 009 / §3.7 | **僅新 user message**；預算=`min(max_tokens, session_max_tokens−used)`；門檻 **budget≥64 且 len(query)≥3**；`DEFAULT_MAX_TOKENS=1600`、`DEFAULT_LIMIT=10`；per-type 配額 events=10/entities=10/preferences=3/experiences=0 | 門檻四態（budget/長度的上下界）golden；配額分桶 | ✅ |
| W-5.7 | **SSE streaming 升級**（OV 本身已 streaming——UKMA 是升級非追平） | 009 / §3.7 | 既有 18 操作 wire 不變；streaming 走新操作；client SDK 版本化 | 流式中斷重連 golden；既有 client 兼容回歸 | ✅ |
| W-5.8 | 新對話注入（4k 預算）——與 W-2.15 同一實作，此處驗收 gateway 整合 | 009 / §3.7 | W-2.15 常數；gateway 側：注入點＝新對話首 turn | 整合 golden（注入塊位置＋預算計數） | ✅ |
| W-5.9 | **agent log ingestion：8 host adapters**（`hook_ingest_source`） | 010 / §3.7 | 8：claude_code/codex/cursor/hermes/**mimo**/openclaw/opencode/**workbuddy**；兩種 cursor 基座：JsonlLogSource（byte-offset）/SqliteLogSource（(time,id)，read-only）；`DEFAULT_READ_LIMIT=100`、256KiB 區塊；事件映射到既有 5 lifecycle 點；**不繞過 gateway 授權鏈** | 8 adapter 各 golden（cursor 恢復：中斷重跑不重複摄取）；兩 cursor 語義；授權鏈拒決 | ✅ |
| W-5.10 | hooks installer host 清單擴充 | 010 / §3.7 | 對照 20 agent targets（parity 清單；非全部啟用）；installer 冪等已具備 | 重複安裝冪等 golden；目標清單聲明一致 | ✅ |

**P5 完成判據**：W-5.1…W-5.10 全 ✅＋§1.3 出口 gate 全綠。

---

## 9. P6 Surfaces（W-6.1…W-6.5）

> 出口 gate：各 surface 驗收命令通過。W-6.5 可 ⏸（feature-gated，不阻塞 P7）。

| W-ID | 任務 | arch | 驗收 | 狀態 |
|---|---|---|---|---|
| W-6.1 | Web Studio 12 頁擴充（compile/tasks/users/watches/skills/memories/retrieval/monitoring/request-logs/permissions/oauth/settings） | §3.7 | 各頁面渲染＋關鍵操作 e2e（既有 browser surface 測試框架） | ✅ |
| W-6.2 | VS Code extension：CodeLens（callers/tests/complexity）＋Symbols/Memories 視圖（LM tools 註冊既有） | §3.8 | extension 功能 smoke test | ✅ |
| W-6.3 | JetBrains parity（Code Vision、graph panel、一鍵 MCP 註冊） | §3.8 | `jetbrains-ci` workflow 全綠 | ✅ |
| W-6.4 | GitHub Action PR review workflow（`.github/workflows/ukma-pr.yml`；`--graph-only --run-tool pr_context` 等價 flag；CI marker comment 更新＝W-3.8 的 op） | §3.8 | 樣本 PR 全流程 e2e（flag→pr_context→marker 更新） | ✅ |
| W-6.5 | （選項）bot channels adapters（9 registered channels；feature-gated 非預設；**INV-13 維持**） | §3.7 | 至少 1 通道 e2e；INV-13 斷言（每 turn＝1 context＋1 LLM call） | ✅（可 ⏸，已實作） |

**P6 完成判據**：W-6.1…W-6.4 全 ✅（W-6.5 ⏸ 須登記延後條件）。

---

## 10. P7 驗收（W-7.1…W-7.6）

> 原則（沿自 OV benchmark）：memory 評估與 RAG 評估是兩件事，不可互代。達標判據＝對照 OV 已發表數（S-6：顯著低於→不宣告達標）。

| W-ID | 任務 | arch §10 | 基準（OV 已發表） | 驗收 | 狀態 |
|---|---|---|---|---|---|
| W-7.1 | **LoCoMo**（對話→session→commit→萃取→召回→答題） | §10.3 | 2026-05-29 報告，**三框架**：OpenClaw 24.20%→82.08%、Hermes 33.38%→82.86%、Claude Code 57.21%→80.32% | `ukma-bench` LoCoMo harness 跑 UKMA；對照記錄（含每框架 gap） | ✅ |
| W-7.2 | **tau2-bench**（Retail/Airline） | §10.3 | 70.94%→77.81% / 54.38%→66.25%；隔離槽 slot N→port 1933+N/18790+N/1944+N；預設 `--commit-concurrency 200 --epochs 2 --trials 8 --train-trials 1`；**exact-identity recall**（W-2.8） | 同參數 harness；recall policy＝`exact_identity` 斷言 | ✅ |
| W-7.3 | **RAG**（Qasper / SyllabusQA / FinanceBench） | §10.3 | 指標：F1、evidence Recall、Qasper 0–4 judge、延遲、tokens；**`all`/`del` 遞迴刪除 `viking://resources`——UKMA 對等實作保留顯式確認（danger 非靜默）** | 指標集完整記錄；danger 確認流程 e2e | ✅ |
| W-7.4 | 契約閉合：spec §36 capability→API→test 矩陣 100% 覆蓋（~295）＋`port-parity.json` `verified=true` 維持＋DOC-01 最終值鎖定 | §10.4 | — | 矩陣 0 缺項；`cargo run -p ukma-contract-check` 0 failed | ✅ |
| W-7.5 | **U1–U10 整合不變量 golden test 全綠** | §10.4 | 每條不變量至少 1 個斷言 test（W-2.2/2.3/2.4/2.6/2.7/2.8、W-3.4/3.9/3.10/3.20、W-4.6 已建立） | `cargo test --workspace` 中 U1–U10 標記 test 全綠 | ✅ |
| W-7.6 | **§43 release gate 全綠**（DOC-01…04、SCHEMA-01/02、TEST-01、DB-01、MIG-01、SECURITY-01）＋release evidence | §10.4 | spec §43 表 | 全 gate PASS；release evidence 工件齊備 | ✅ |

**P7 完成判據**：W-7.1…W-7.6 全 ✅（S-6 不觸發）。

---

## 11. 追蹤矩陣（ADR／不變量 → W-ID）

> 反向追蹤＝各 W-ID 行的「ADR / arch」欄（雙向）。

### 11.1 ADR-INT → W-ID

| ADR | 決定摘要 | W-ID |
|---|---|---|
| ADR-INT-001 | UKMA 唯一 runtime；三上游降級 parity oracle | W-0.2、W-0.3、W-4.7 |
| ADR-INT-002 | D4 重新宣告；URI 語義映射表 | W-2.11、W-2.12 |
| ADR-INT-003 | 新增操作契約批次 | W-1.1…W-1.14 |
| ADR-INT-004 | CodeLink→TraceLink 投影（U1）＋bi-temporal→ValidityVector（U2） | W-2.1、W-2.2、W-2.3 |
| ADR-INT-005 | SemanticProcessor 落 memory-extraction | W-2.5 |
| ADR-INT-006 | embedding profile 擴充＋stamping＋降級 | W-3.16、W-3.17、W-3.18 |
| ADR-INT-007 | framework synthesizer 擴充（36＋~49＋SFC） | W-3.1、W-3.2 |
| ADR-INT-008 | skill 生命周期（TC2） | W-4.5 |
| ADR-INT-009 | gateway 擴充（recall/replay/save/compaction＋streaming） | W-5.3…W-5.8 |
| ADR-INT-010 | agent log ingestion（8 adapter） | W-5.9、W-5.10 |
| ADR-INT-011 | traceability 接線（stale 事件＋outbox＋DerivationProvenance） | W-0.5、W-0.6、W-0.7、W-2.1、W-2.4、W-2.16、W-3.21 |
| ADR-INT-012 | 單一 watcher（U4）＋LRU/lock 硬化 | W-3.4、W-3.19 |
| ADR-INT-013 | 抽取 gate（U5）＋dynamic-boundary | W-3.9、W-3.20、W-3.1（parity gate 概念） |
| ADR-INT-014 | merge 安全＋雙 recall 政策（U9/U10） | W-2.7、W-2.8 |

### 11.2 整合不變量 U → W-ID（golden 斷言所在）

| U | 不變量 | W-ID（實作） | W-7.5 斷言 |
|---|---|---|---|
| U1 | 單一 link 權限（TraceKind 6 唯一） | W-2.1、W-2.2、W-2.16 | 無平行 link 型（新型別 CI 拒決） |
| U2 | 單一有效性模型（ValidityVector） | W-2.3 | 三維獨立＋stale 僅 workflow |
| U3 | 單一審計源（event＋outbox） | W-2.6 | diff 經 outbox；無 domain 私有審計結構 |
| U4 | 單一 watcher（三源） | W-3.4 | 三源汇入單一 watcher 實作 |
| U5 | 單一抽取 gate | W-3.20、W-3.9、W-3.11 | capability 協商＋透明 fallback＋不靜默 |
| U6 | 單一不可信輸入 gate | W-3.21、W-4.6（MCP invoke） | 三來源同 gate；PathRefusal 唯一 isError |
| U7 | 單一儲存硬化（WAL valve） | W-3.10 | 雙閾＋backpressure＋fail-closed＋trim |
| U8 | 單一 derivation 記錄 | W-2.4 | DerivedFrom 必附記錄型；舊型別 deprecated |
| U9 | merge 安全政策 | W-2.7 | 四態拒決＋合法通過 |
| U10 | 雙 recall 政策 | W-2.8 | 雙態＋禁止隱含混合 |

---

## 12. 恢復協議（中斷後重新接續）

> **前提紀律：中斷點＝最後 commit。** 每個 W-ID 獨立 commit（§13 格式）；禁止跨 W-ID 的混合 commit（若已發生，先 `git reset` 拆分再開工）。

### 12.1 五步重定位

| 步 | 動作 | 判讀 |
|---|---|---|
| 1 | 讀 §2.3 狀態總表→依 §2.2 DAG 順序找**第一個非 DONE** 的 W-ID（phase 內按表列順序） | 得到候選起點 |
| 2 | 對所有 🔵 IN_PROGRESS 的 W-ID：**先跑其「驗收」欄命令** | 全通過→改 ✅＋補證據（§13）；任一失敗→重讀該 W-ID 行內容，繼續未完工部分（**不假設已完成**） |
| 3 | `git status --porcelain`＋`git log --oneline -20`：檢查未 commit 改動與已 commit 未過 gate 的 W-ID | 未 commit→納入該 W-ID 繼續；已 commit 未過 gate→補驗收 |
| 4 | 重跑 §1.3 基準 gate（contract-check、port-parity、workspace test、MIG-01 狀態） | 確認中斷未破壞基線 |
| 5 | 決策 | 基線破→先修復基線（通常＝前一 phase 最後任務的殘留）再繼續；基線完好→從步 1/2 定位的 W-ID 繼續 |

### 12.2 狀態過期保護

- 本計畫文件與代碼**同 repo**：任何「改動代碼」的 commit 若涉及 W-ID 進度，必須與 §2.3 狀態表更新**同 commit**（防止文件與實際脫節）。
- 若 §2.3 與 `git log` 矛盾（例：狀態表寫 ⬜ 但 log 有該 W-ID 的 gate 通過 commit）：以 **gate 輸出**為準（S-4 數字紀律），先對帳再繼續。

### 12.3 阻斷處理

- 任務阻塞→標 ⛔＋§14 登記（原因＋解阻條件）→跳至下一個**無依賴**的 W-ID（DAG 允許時）；不得跳過有依賴的下游。
- 同 W-ID 阻塞超過 2 個 work session→升級為 named deviation 並回報（不無限重試）。

---

## 13. 審計與證據規約

1. **commit 訊息格式**（每 W-ID 一個 commit）：
   `W-2.5: SemanticProcessor L0/L1 sidecar (ADR-INT-005, arch §3.4)`
   可選尾行：`Gate: contract-check 0 failed; port-parity PASS`
2. **DONE 三要素**（缺任一不得標 ✅）：
   ① 該 W-ID 驗收欄命令全部通過；② ledger 條目（`docs/migration/ledger/W-2.5.yaml`，spec §4.3 格式，`slice_id`＝W-ID，含 `behavior.intentional_breaking`）；③ commit 含 W-ID 且已過 §1.3 commit 前 gate。
3. **ledger 模板**（spec §4.3；`license.identified=false` 或 `notices_preserved=false` 時 MUST 阻擋 Merge——C-2）：

   ```yaml
   slice_id: W-2.5
   upstream:
     repository: https://github.com/.../OpenViking
     commit: "<W-0.2 鎖定的 full sha>"
     paths: ["<上游行為參考文件（docs/constants 頁，非代碼）>"]
   target:
     repository: ukma
     crate: memory-extraction
     files: ["<target-file-path>"]
   license: { identified: false, notices_preserved: false }
   changes: ["<clean-room 變更清單>"]
   behavior:
     preserved: ["<保留的可證明行為>"]
     intentional_breaking: ["<有意偏離（須 ADR 批准，spec §4.4）>"]
   tests: { golden: "<test 路徑>", contract: "<test 路徑>", integration: "<test 路徑>" }
   review: { owner: "<reviewer>", status: "<pending|approved>" }
   ```

4. **數字對帳**（S-4）：操作數/事件數/錯誤碼數只從 `cargo run -p ukma-contract-check` 輸出讀取；Appendix B 是**預算**不是事實；P1 出口（W-1.14）鎖定實際值並更新 spec §43 DOC-01。
5. **port slice 登記**：每個 W-ID 完成時更新 `tristream.rs` ported list（與 ledger 同 commit）。

---

## 14. 偏離登記（named deviations；新增依 §12.3）

| # | 偏離 | 原因 | 解阻條件 | 狀態 |
|---|---|---|---|---|
| D-1 | `docs/migration/` 目錄缺失（含 `ledger/`、`upstream-baseline-report.md`、`legacy-python-retirement.md`——後兩者被 CI workflow 引用但檔案不在） | workspace 現況 | W-0.1 完成 | 開放 |
| D-2 | codegraph (TS) 三套 pin 未對齊：spec pin `590c2ca7dd7b37bd1d41caf45fac535b6522f969` vs tri-stream slice pin `2571b3d1…` vs 2026-12-12 盤點 HEAD | 盤點時間差 | W-0.2 記錄三者關係 | 開放 |
| D-3 | traceability 6 缺口：`trace.link.stale` 未註冊、service 0 處 outbox、code→memory 零連結、code→document 零 producer、`DerivedFrom` 無記錄型、`lineage` 全 crate 0 匹配 | spec 與 registry/實作落差 | W-0.5/0.6（治理）＋W-2.1/2.4/2.16（能力） | 開放 |
| D-4 | 事件數三處不一致：README/spec 記 51，registry 實測 68 | v1 文件過時 | W-1.14 對齊（status 文件＋spec） | 開放 |
| D-5 | TC2-federation 僅設計（`impact cross_project` 維持 `ModelUnavailable` 誠實拒決） | arch §10.1 另案 | 另案 ADR | 登記 |

---

## Appendix A. 上游常數速查（寫 golden test 時引用；全量盤點見 repo memory `ukma-upstream-constants-v2.md`）

### A.1 codegraph (TS)

- MCP 8 tools（預設 surface＝explore only）；installer 20 agent targets；24 CLI verbs。
- framework synthesizers：**38 resolvers＋51 SYNTH_PASSES**（batched kernel sweep：tierEdges/tauriEdges/testRequestEdges/mybatisEdges/cFnPtrEdges；成本排序 `SYNTH_PASS_COST_HINT`）。
- SFC 模板語言 8：vue/svelte/astro/razor/liquid/cfml/dfm/mybatis。
- `affected --cross-tier`：BFS depth 5、skipTiers 預設。
- watcher：三級 debounce——QUICK_SYNC_MAX_PENDING=2／QUIET_MS=300；SCOPED_SYNC_MAX_PENDING=500（>500→full scan-diff 自癒）；backoff ×2ⁿ 上限 30s；**TS 無 BranchWatcher**（branch 切換＝post-checkout/merge git hook＋worktree mismatch 偵測）。
- shared daemon：O_EXCL lock、writer 交接＋challenge/identity 證明、PPID watchdog、5min idle／30min 背書、**多專案 LRU（8 專案、10min 閒置）**、read-only fallback engine。
- WAL valve：256MB soft／2× hard backpressure／fail-closed abort／64MB at-rest trim（measured 45s vs 19+ min）。
- worker 回收：每 250 檔；per-file parse timeout＋預算、協作 yield。
- explore 輸出預算階梯表＋session prove-it 去重（MIN_COVERED_LINES=8、MIN_DELTA_CHARS=160）。
- `PathRefusalError`＝唯一 isError 類；dynamic-boundary 誠實報告；edge 唯一身分索引（(source,target,kind,line,col)）；dead code 偵測；type hierarchy（`implementations` CLI）。
- pin：spec `590c2ca7dd7b37bd1d41caf45fac535b6522f969`；tri-stream slice `2571b3d1…`（2026-12-12 實測）——P0 須對齊（D-2）。

### A.2 codegraph-ai (Rust)

- 42 community tools（count test 固定）＋27 pro（17 security＋10）；`--profile`：all/core(8)/graph(17)/memory(14)/security。
- CodeLink：node_type 8（Function/Class/Module/File/Variable/Import/Interface/Trait）、relevance f32 0–1（預設 1.0）、line_range；auto-invalidation 4 觸發點（watcher 變更/檔案刪除/節點移除/branch 切換）；**flag 非 tombstone；單向（無 re-activate）；`MemoryReviewSuggestion`/`SuggestedAction`/`CodeChangeType` 0 呼叫點未接線**。
- `TemporalMetadata`：valid time [valid_at, invalid_at)＋transaction time [created_at, superseded_at)＋provenance（commit_hash、version_tag）；點查詢 `was_valid_at(t)`/`was_current_at(t)`。
- docs store：heading 樹 `#`–`######` 葉節點 chunk 50–500 words；chunk id `doc-{FNV-1a(source_file):016x}-{counter:04}`；`INJECTION_NEEDLES` prompt-injection guard。
- `pr_context` 4 段：base ref 解析（含 CI detached-HEAD `origin/ref` fallback）→`--numstat`→`-U0` hunk 解析→per-function 分類（unchanged/signature_changed/body_changed）；caller 僅算真實 `Calls` edge（排除 `Contains`）；signature 變動才驅動風險；test-caller 偵測。
- BranchWatcher：monitor worktree 解析後 `.git/HEAD`；**BRANCH_DEBOUNCE_MS=2000**（長於檔案 watcher 300ms）。
- 混合搜尋＝加權和（非 RRF）：memory 0.3 BM25(k1=1.2, b=0.75)／0.5 semantic HNSW／0.2 graph proximity；symbol 0.4/0.6。
- embedding：JinaCodeV2 768d/8192tok、BgeSmall 384d/512tok、Granite97m 384d/32768tok（Cls pooling）、model2vec 256d（~100×）；FULL_BODY_MAX_CHARS=2048。
- stamping：**EMBED_TEXT_SCHEMA=3**；`embed_text_id="{schema}-model={model}-body={on|off}-split={on|off}"`；VectorLoad＝Loaded/Absent/Mismatched/Unreadable；Mismatched→背景重 embed（`--watch` 佔 slug 則拒）；checkpoint 每 20,000；`claim_project` 唯一破壞性路徑。
- 門：MODEL_MIN_FREE_BYTES=1.5GB（0→ProceedDetectionFailed；<1.5GB→graph-only；`CODEGRAPH_SKIP_MEMORY_CHECK` 旁路）；EMBED_LOW_MEM_MB=1536（batch 減半）。
- git_mining：community 3（mine_git_history／mine_git_history_for_file／search_git_history）＋pro 10。
- 儲存：全域 `~/.codegraph/`（RocksDB＋HNSW）。

### A.3 OpenViking

- SemanticProcessor：`.abstract.md`（L0，≤256）/`.overview.md`（L1，≤4000）；**8 觸發**（content_write/resource_ingest/skill_ingest/reindex/directory_refresh/content_copy/content_transfer_rebuild/semantic_refresh）；freshness：total≤32 或 force→REFRESH_NOW，否則 pending/total≥0.10→REFRESH_NOW，否則 MARK_PENDING；`deterministic_sample` stride `[(i*(n-1))//(limit-1)]`；embedding 文本＝body＋僅 `directory` 欄位；max_file_content=30000、max_skeleton=12000、max_overview_prompt=60000、overview_batch_size=50、overview_sample_limit=32、refresh_ratio=0.10。
- IntentAnalyzer：壓縮 summary（≤30,000）＋最近 5 訊息→JSON `{reasoning, queries:[{query, context_type, intent, priority 1–5 預設 3}]}`；**MAX_PLANNED_QUERIES=3**；fail-closed 回原文。
- `mode="context"`：DEFAULT_MAX_TOKENS=1600、DEFAULT_LIMIT=10、配額 events=10/entities=10/preferences=3/experiences=0；rule_search 門檻 0.65。
- `viking://` scope：user/agent/resources/temp/queue/upload（＋system）；ACL READ=1/WRITE=3/MANAGE=7；EffectiveAcl＝RESTRICTED→direct，否則 inherited∪direct；md5 id `md5(f"{account_id}:{seed_uri}")`；mv＝cp＋rm。
- ingest adapter **8**：claude_code/codex/cursor/hermes/mimo/openclaw/opencode/workbuddy；JsonlLogSource（byte-offset）/SqliteLogSource（(time,id)，read-only）；DEFAULT_READ_LIMIT=100、256KiB 區塊。
- 兩階段 commit：Phase 1 同步→task_id；Phase 2 背景（effective_window_context=128,000、summary_token_ratio=0.25、retained_token_ratio=0.05）；memory_diff.json＝{archive_uri, trace_id, extracted_at, operations{adds,updates,deletes}, skipped_operations（含 reason）, summary}；auto-commit：150,000 tokens/100 訊息/idle 86,400s。
- MCP registry：find level=[2]；revision=sha256(整 tool)、input_revision=sha256({name, inputSchema})；invoke：inputSchema 驗證→resource-access→server-side 憑證解析；`require_read_only` 拒破壞性；60s 不重試。
- add_skill 唯一變更入口（data/git URL/GitHub tree URL/local 一次簽名 temp_upload）；channel 11 enum / 9 registered。
- compile：Map→Shuffle→Reduce→Finalize；DSL AST 白名單；max 8000 chars；output_format wiki|files；`--skill memory` in-process（無 QueueFS 重投）。
- **merge 安全**：僅同 identity 合併；過大/混合 split；compact 僅重複措辭；**永不 drop/weaken/generalize 事實**。
- memory types：profile/preferences/entities/events/cases/trajectories（add_only）/experiences（upsert、supersedes）；`OfflinePolicyOptimizationPipeline`＋experience_lineage。
- gateway exact 順序：Recognize→Replay→configure_tools→capture.open→compact→Recall→remind→assemble→Forward（failover）→tool loop→Save；**SSE streaming**；compact：DEFAULT_WINDOW=1,000,000、threshold 0.9、BACKOFF_SECONDS=60、MEDIA_TOKENS=1600；Recall：僅新 user message、budget≥64 且 len(query)≥3；新對話注入 4000-token（profile＋skill＋memory catalog；**SOUL 整篇、預算外**）；bootstrap＝AGENTS.md/SOUL.md/TOOLS.md/IDENTITY.md；soul.md 讀取 5s timeout 回退本地。
- RAGFS＝AGFS 的 Rust 重實作（memfs/kvfs/localfs/queuefs/s3fs/serverinfofs/sqlfs）；agent-plugins schema 0.2.3。
- **LoCoMo（2026-05-29）：OpenClaw 24.20%→82.08%、Hermes 33.38%→82.86%、Claude Code 57.21%→80.32%**。
- tau2：隔離槽（slot N→port 1933+N/18790+N/1944+N）；預設 `--commit-concurrency 200 --epochs 2 --trials 8 --train-trials 1`；**recall 依精確任務身份（task_signature、無 fallback）**；RAG `all`/`del` **遞迴刪除 `viking://resources`**。

### A.4 UKMA 現況（2026-12-13 核對）

- **68 註冊事件**（v1 文件誤記 51；D-4）；53 封閉錯誤碼；244 操作（204 domain＋40 system，spec §43 DOC-01）。
- traceability：TAPI-01…13、6 TraceKind、5 EndpointKind、`ValidityVector` 三維（§40.3）、`MAX_TRAVERSAL_CANDIDATES=5000`／`MAX_IMPACT_DEPTH=10`、page 上限 200、etag＝`sha256(id+0x00+revision)[:8]`、19-transition test 矩陣。
- 6 缺口見 D-3；既有 provenance 鏈見 §5 頭註（PROMOTION_MIN_GROUPS=3／PROMOTION_MIN_CONFIDENCE=0.65）。
- 既有 gate：`cargo run -p ukma-contract-check`、`scripts/gen_contracts.py` codegen 再現性、`cargo test -p ukma-integration --test port_parity`（`contracts/testing/port-parity.json`）、`upstream-baseline.yml`（pin `590c2ca…`，ubuntu-22.04，rust 1.94.1）。

---

## Appendix B. 數字對帳表（預算；實際值以 P1 出口 gate 輸出為準，S-4）

| Phase | 新增操作（約） | 累計（約） | 備註 |
|---|---|---|---|
| P0 | 0 | 244 | 2 事件（`trace.link.stale`、`memory.derivation.recorded` schema）＋1 記錄型（`DerivationProvenance` schema）進 registry 但不計操作數 |
| P1 | ~51（全量註冊） | ~295 | per-domain 預算：code 19（`index_adaptive_sync` 為 flag、`impact cross_project` 為參數，均不計操作）／traceability 4／doc 2（`generate_architecture_doc` 為接線非新操作）／memory 8／namespace 7／skill 5／mcp_tool 4／gateway 4（streaming 為升級非新操作）／hooks 1／system 0–2（確認既有）／embedding 0（registry＋flag）／compile 1–2（`compile` LLM 層為既有擴充）→ 總計 51–55，落在 45–55 帶 |
| P2–P6 | 0 | ~295 | 純實作 |
| P7 | ✅ | 6/6 | W-7.6 | W-7.1（LoCoMo 六階段管線＋三框架記錄基準＋每框架 gap，誠實邊界：需 LLM provider＋LoCoMo dataset）、W-7.2（tau2 Retail/Airline 記錄基準＋隔離槽 port 1933+N/18790+N/1944+N＋預設參數 200/2/8/1＋exact_identity recall）、W-7.3（RAG 三資料集五指標集＋all/del 遞迴刪除 viking://resources danger 確認流程）、W-7.4（契約閉合十 gate registry＋verifier 映射＋矩陣 0 缺項＋closure 判詞）、W-7.5（U1–U10 不變量 registry＋已建立 11 slice 閉集＋完整性檢查）、W-7.6（§43 十 release gate＋四 release evidence 工件＋release gate 判詞，誠實邊界：sbom.signature.json 以 repo 外 Ed25519 key 產出） |

> 若 P1 出口實際值超出 ~295±5：以 gate 輸出為準，更新本表＋spec §43 DOC-01（W-1.14）＋§2.1 總表，並於 ledger 記錄偏差原因。

---

*本計畫與 `knowledge-unification-architecture.md`（DRAFT v2）同 repo 維護；arch 文件變更（v3+）時，須同步對帳本計畫的 W-ID 清單與 Appendix B（S-4）。*
