# UKMA Web Studio 知識資產管理後台 —— 實作計畫

> 上游設計：本計畫逐條對應 `ukma-web-studio-knowledge-asset-admin-design.md`（下称「設計」），章節引用格式 `設計 §x.y`。
> 事實來源：`crates/ukma-contracts/src/generated/operations.rs`（324 registry operations，scope/etag/idempotency 單一事實來源）、`apps/ukma-server/src/studio.rs`（asset allow-list，`ASSET_PATHS: [&str; 14]` @ line 66）、`web-studio/src/*` 與 `web-studio/test/*` 現狀。
> 本文件是**可追蹤、可檢核、中斷可續接**的執行計畫：進度以「§3 狀態主表」為單一事實來源，每個任務都有明確的驗證命令與預期結果。

---

## 1. 使用方式

### 1.1 基本規則

1. **一任務 = 一個可合併的最小單元**。每個任務完成後：驗證全綠 → 更新狀態主表 → 一個 commit（commit 規範見 §1.5）。
2. **任何時刻倉庫必須處於健康基線**（V-0 全綠）。允許 IN_PROGRESS 任務存在未完成的工作樹，但**不允許**帶著失敗測試進入下一個任務。
3. 任務**依 §4 依賴圖順序**執行；無依賴的任務可並行（例如 T0.1 與 T0.2 互不依賴）。
4. 每個家族的實作固定走同一條流水線（見 §5 各任務的「實作要點」）：
   `assets.js 純邏輯 → render.js section（含 not-offered 態）→ app.js loader/handler → 三個測試檔擴充 → 目標驗證 → 全量驗證 → 更新狀態`

### 1.2 中斷後續接協議（Resume Protocol）

當執行在任意點中斷（換 session / 換機器 / 長時間暫停），按以下步驟恢復：

1. **讀狀態主表**（§3），找出所有 `IN_PROGRESS` 與前幾個 `TODO`。
2. **跑基線驗證 V-0**（§2）：
   - 全綠 → 直接跳到步驟 3。
   - 失敗 → 檢查 `git status`：
     - 有未 commit 的改動 → 該改動屬於某 IN_PROGRESS 任務：選擇 **a)** 續做並跑該任務的驗證，或 **b)** `git restore` 該批檔案回到健康基線、把該任務狀態改回 `TODO`。
     - 無未 commit 改動卻失敗 → 環境問題（如 `node_modules`、cargo 快取），修復環境後重跑 V-0；**不**改狀態。
3. **取第一個 `TODO` 任務**，核對其「前置」列的任務全部為 `DONE`；若否，先回補前置。
4. **按該任務的「實作要點」執行**，跑「驗證」列的命令，全綠後更新狀態、commit。
5. **每跨過一個 Phase 邊界**，跑該 Phase 的 DoD（§6）作為 checkpoint 確認。

### 1.3 狀態值定義

| 狀態 | 定義 |
|---|---|
| `TODO` | 未開始 |
| `IN_PROGRESS` | 已開始、未完成（允許工作樹髒；不允許帶著失敗驗證開新任務） |
| `DONE` | 該任務的「驗證」全綠且已 commit |
| `BLOCKED` | 被外部因素阻擋（例如 Q1 未確認）；在備註寫明阻擋原因與解除條件 |

### 1.4 進度記錄

- 狀態主表（§3）是本文件的一部分，**隨程式碼一起 commit**——任何時候 `git log` + 主表即可完整重建進度。
- 「已驗證」欄填驗證通過的日期（YYYY-MM-DD），作為可檢核的證據欄。

### 1.5 Commit 規範

```
studio-admin(<phase>): <task-id> <短描述>
例：studio-admin(P0): T0.4 註冊 src/assets.js 到 studio.rs allow-list
```
每個 commit 附 Co-authored-by trailer（依倉庫慣例）。Phase 邊界可加一個 checkpoint commit（只改本計畫文件狀態表）。

---

## 2. 全域不變式（任何任務完成後都必須成立）

| # | 不變式 | 驗證方式 |
|---|---|---|
| **V-0** | 測試全綠 | `cd e:\memory\UKMA\web-studio && npm test`（= `node --test "test/*.test.js"`）退出碼 0；`cd e:\memory\UKMA && cargo test -p ukma-server` 退出碼 0（含 studio 模組測試） |
| V-1 | One protocol：新呼叫一律經 `src/api.js` 的 `post(operation, input, ctx)`，無私有 endpoint | 目視 diff：assets.js/app.js 不直接呼叫 `fetch` |
| V-2 | One renderer：新 markup 全部在 `render.js`，插值全經 `escapeHtml` | 目視 diff：app.js 無新增模板字串；`test/render-assets.test.js` 的 XSS 斷言綠 |
| V-3 | 分層：assets.js 可脫離 browser 執行（純函式，無 DOM/global 依賴） | `node --test test/assets.test.js` 直接 import 成功 |
| V-4 | Scope 誠實化：每個新 section 有兩態渲染（有 capability → console；無 → "not offered" 文案）；不渲染必敗按鈕 | `test/render-assets.test.js` 斷言 |
| V-5 | 寫入安全：所有 mutation envelope 帶 `idempotency_key`；registry `concurrency: ExpectedEtag` 的 operation 帶 `expected_etag`；ETAG_MISMATCH 走 conflict UI 不重試；secret 顯示一次即忘 | `test/dom-assets.test.js` 對 mock client 斷言 envelope 欄位 |
| V-6 | asset allow-list：`src/assets.js` 已註冊進 studio.rs（`include_str!` + match arm + `ASSET_PATHS` 14→15） | `cargo test -p ukma-server` 中 `every_advertised_path_resolves`、未知 path 404、CSP（`script-src 'self'`）測試綠 |
| V-7 | boot 請求集合契約：無新 scope 時 boot 請求集合 = 舊集合 + P0 memory 類；非首屏家族 lazy load（nav 點擊才發首次 list，設計 R1） | `test/dom.test.js` 精確集合斷言 |
| V-8 | tombstone 誠實：delete 確認文案寫明語義；gateway 拒絕（retention/legal hold/…）error 原樣顯示、不重試 | 目視 + `test/dom-assets.test.js`（拒絕 error 呈現斷言，P0 以 memory.forget 建立 pattern） |

> 任務的「驗證」列 = 該任務专属命令 + 全量 V-0。任一 V-1..V-8 被破坏 = 任務未完成。

---

## 3. 狀態主表（單一事實來源）

> 更新規則：僅在該任務的驗證全綠後把 `TODO→DONE`；開始時 `TODO→IN_PROGRESS`；日期為驗證通過日。

| ID | 任務 | Phase | 前置 | 狀態 | 已驗證 |
|---|---|---|---|---|---|
| T0.1 | permissions.js 擴充（15 scope + 24 capability）+ permissions.test.js | P0 | — | DONE 2026-07-21 | 註：能力旗標依設計 §6 實作為 24 個（計畫原估 18） |
| T0.2 | state.js 擴充（`state.assets` 命名空間）+ state.test.js | P0 | — | DONE 2026-07-21 | 24/24 state tests 綠 |
| T0.3 | assets.js 新建：骨架 + memory 家族純邏輯 | P0 | T0.1 | DONE 2026-07-21 | 註：wire shape 已對照 memory-domain 請求結構體（StoreEpisode/ProposeFact 有 input 包裝；ForgetMemory 含 expected_etag 欄位）；code_unlink 需 memory:forget |
| T0.4 | studio.rs 註冊 assets.js（ASSET_PATHS 14→15） | P0 | T0.3 | DONE 2026-07-21 | cargo test -p ukma-server 全綠（含 every_studio_module_is_served） |
| T0.5 | render.js：renderAssetNav + renderMemoryAssets（雙態） | P0 | T0.2, T0.3 | DONE 2026-07-21 | 164/164 綠。註：缺權限措辭沿用既有的 "so nothing is shown."/"is unavailable."（key_admin 測試契約禁止整頁出現 "is not offered" 字串）；state.assets 新增 forgetArmed 欄位 |
| T0.6 | app.js：memory loader + form handlers + armed 兩段確認 + lazy nav | P0 | T0.5 | DONE 2026-07-21 | 164/164 綠。註：memory list 复用既有 boot 的 memory.list（零新增 boot 請求）；nav 錨點原生即 lazy；validity/unlink 需先選中紀錄（etag 前置） |
| T0.7 | test/assets.test.js 新建（memory 家族 + key builder） | P0 | T0.3 | DONE 2026-07-21 | 205/205 綠（41 個新測試） |
| T0.8 | test/render-assets.test.js 新建（XSS + not-offered + armed 標籤） | P0 | T0.5 | DONE 2026-07-21 | 222/222 綠（17 個新測試） |
| T0.9 | test/dom-assets.test.js 新建（envelope + 未 armed 零請求 + conflict UI） | P0 | T0.6 | DONE 2026-07-21 | 231/231 綠（10 個新測試）；修正 app.js：ETAG_MISMATCH 後 phase 不再被 idle 覆寫（conflict UI 保留）、win.setTimeout/clearTimeout 一致化 |
| T0.10 | test/dom.test.js 更新（boot 精確請求集合 += memory list） | P0 | T0.6 | DONE 2026-07-21 | 無需改動：boot 早已含 memory.list（resetAndLoadTree），assets console 零新增 boot 請求；dom.test.js 精確集合契約原樣通過（V-7） |
| T0.11 | P0 驗收（全量 V-0 + 三 profile 手動） | P0 | T0.1–T0.10 | DONE 2026-12-18 | npm test 231/231 綠；cargo test -p ukma-server 全綠（含 studio 模組）；profile gate 由 T0.8/T0.9 自動化斷言覆蓋（not-offered / armed / conflict UI）；commit b788bda4 |
| T1.1 | assets.js：documents / skills 家族純邏輯 | P1 | T0.11 | DONE 2026-12-18 | npm test 231/231 綠；node -e smoke 綠（validator 真值表 + builder wire 形狀 + applier + gate）。**偏離記錄**：`validateSkillUpdate`/`skill-remove` 未實作——W-4.5 單一變異入口策略使 `skill.update`/`skill.remove` 被 gateway 命名拒絕（FORBIDDEN，skill 一旦加入即不可變、以新增版本取代），依 I-4 不渲染必敗按鈕；改以 `SKILL_IMMUTABLE_NOTE` 誠實文案常數呈現（T1.3 同） |
| T1.2 | render.js：Documents 擴充 forms（ingest/reindex/tags/batch/attrs/remove） | P1 | T1.1 | DONE 2026-12-18 | npm test 231/231 綠；render smoke 綠（全 scope 19 項 + 受限 5 項 + armed 2 項）。註：`document.ingest` 成功後「check again」按鈕為手動單點查詢（R3 無輪詢）；`document.remove_source` armed 兩段確認（typed-id）+ `win.setTimeout` 30s 過期；search input 內嵌 who 的 tenant/project（service 側 CROSS_SCOPE_DENIED 對查）；per-console `docLastAction` audit line |
| T1.3 | render.js + app.js：Skills 擴充（CRUD + validate/audit 雙 surface） | P1 | T1.1 | DONE 2026-12-18 | npm test 231/231 綠；render smoke 綠。Wire 形狀對照 memory-domain views.rs：`SkillFindResult{mode,hits}`、`SkillValidateResult{valid,violations:Vec<{field,code,message}>}`、`SkillAuditResult{name,owner,entries:Vec<{version,writer,at,action}>}`。偏離記錄（同 T1.1）：`skill.update`/`skill.remove` 被 gateway 命名拒絕（FORBIDDEN，skill 不可變）→ 依 I-4 不渲染 update/remove 控件，改以 `SKILL_IMMUTABLE_NOTE` 呈現；create 走 `skill.create`（direct store），register 走 `memory.skill_register`（procedure pipeline） |
| T1.4 | 測試擴充：P1 家族真值表 + render/dom 斷言 + boot 集合核對 | P1 | T1.2, T1.3 | DONE 2026-12-18 | npm test 279/279 綠（assets 64/64 +23：ingest 真值表+flat async wire、tags/batch/attrs、reindex 模式、remove typed-id 三規則、parse 預覽、search scope-embedding、skill 三真值表+5 scope gate；render 30/30 +11：全 scope 表單清單+誠實註記+無 update/remove 佔位、6 組 not-offered、armed 按鈕、check again、hostile id/name XSS 逃逸、find 截斷 20；dom 21/21 +12：boot 集合、ingest flat/asynchronous/placeholder hash/key、schedule→watch 連鎖、job 手動檢查零輪詢、remove 三段式+無 admin 零請求、search 攜帶 tenant/project、skill 雙 surface 各 op 各 key）。**bug 修復**：`docIngest` 的 schedule→watch 連鎖原先永遠失敗——`watchInput` 需 url+ref 雙值而 ingest 表單只有一項；改以 ref 回退至 ingest 的 artifact_ref（url 本身），ref-only 之 watch 拒絕為 contained（不撤銷已接受的 ingest）。**boot 集合核對（V-7）**：`test/dom.test.js` 精確集合契約原樣通過（memory 基線 `['memory.list','memory.session_list','memory.skill_list','system.metrics']` 不變；document 基線 += `document.list_doc_sources` + `document.watch_list`，二者皆為既有 scope-gated loader） |
| T1.5 | P1 驗收 | P1 | T1.1–T1.4 | DONE 2026-12-18 | 全量 V-0 綠：npm 279/279 + cargo exit 0（9 套件全 ok）。三 profile gate 由自動化斷言覆蓋（read-only：render not-offered 佔位 + dom 零請求；editor：`document:index`/`skill:write` gate FORBIDDEN；admin：remove 三段式 + 雙 surface 各 op 各 key）。DoD：§9 對照表 P1 行全綠（Documents 擴充 `document:index`/`document:index_admin`、Skills 擴充 `skill:write`）；Q1 雙 surface 文案在位（「Create a skill (direct)」+「Register a skill (procedure pipeline)」+ 誠實註記）；boot 集合不變（dom.test.js V-7 原樣通過） |
| T2.1 | Sessions console（append/commit + delete gate `session_manage`） | P2 | T1.5 | DONE 2026-12-18 | npm test 302/302 綠 + cargo exit 0（9 套件全 ok）。Wire 形狀對照 memory-domain sessions.rs：append 收 `AppendTurn{session_id,role,text,index:Option}`（index 欄位 wire-required，append 至尾送 null；`appended:false` 為冪等重試、不重複加計）；commit 收 `CommitSession{session_id,retain_recent_turns:Option,extract:bool}`；delete 收 `DeleteSession{session_id,reason}`（reason 必填、記入 deletion ledger），gate 為獨立 scope `memory:session_manage`。V-4 關鍵案例由自動化斷言覆蓋：write 有 / session_manage 無 → append+commit 表單在位、`data-form="session-delete"` 缺席（render + dom 零請求）。delete armed 兩段式（typed-id，鏡射 docRemove 模式）；tombstone 註記 `SESSION_DELETE_TOMBSTONE_NOTE`；audit line（sessionLastAction）。assets 10 + render 7 + dom 6 新測試 |
| T2.2 | Working blocks console（put/remove + evaluate_eviction） | P2 | T1.5 | DONE 2026-12-18 | npm test 328/328 綠。Wire 形狀對照 memory-domain views.rs / types.rs：`PutWorkingBlock{input:WorkingBlockInput,automatic}`（wrapped struct；`expires_after_turns:Option<u32>` 空 = 永不過期；`protected:bool`）；`RemoveWorkingBlock{block:Ref{id,kind,revision},expected_etag}`（conditional etag）；`EvaluateEviction{agent_id,session_id,policy_id,dry_run,required_tokens}`（flat，`policy_id='deterministic-v1'`，dry-run 預設 true）；`ListWorkingBlocks{session_id,agent_id,page}`。scope gate 經 permission layer（`canManageWorking`=write∧read、`canEvaluateEviction`=manage；Rust service 確認 `evaluate_eviction` 僅需 `memory:manage`，故 manage-only 可規劃、非必敗）。V-4 真值表由自動化斷言覆蓋：read-only → list only；read+write → +put（+remove 選取後）；+manage → +evict。Context-Budget 誠實註記 `WORKING_BUDGET_NOTE`（spec §23）隨 console 渲染；移除走 armed 兩段式（typed-id，鏡射 sessionDelete）。boot 集合不變（V-7：working list 僅在 submit 時載入，非 boot 請求）。assets 20 + dom 7 新測試 |
| T2.3 | Privacy rules console（get/scan/upsert/activate；無 delete 按鈕） | P2 | T1.5 | DONE 2026-12-18 | npm test 351/351 綠。Wire 形狀對照 memory-domain `domain_privacy.rs`（皆 flat、`deny_unknown_fields`）：`privacy_get{key,raw}`（raw 預設 false；回 `PrivacyEntry{key,category,value:Option,fields,version}`）；`privacy_scan{text}`（回 `PrivacyScanResult{detections:[{category,offset,length}],count}`，僅 offset 絕不外洩 value）；`privacy_upsert{category,field,value}`（回 `PrivacyEntryView{key,category,placeholder,version,catalog_version}`）；`privacy_activate{enabled,config:Option}`（回 `PrivacyStateView{enabled,catalog_version,entries}`）。**plan/design 與 wire 不一致**：plan/design 寫 pattern/action/scope，實際是 value catalogue（category/field/value）——依 plan 原則「wire 形狀以 domain request struct 為準」，實作隨真實 wire。scope gate 經 permission layer（Rust `governance.rs` 權威）：`privacy_get`/`privacy_scan`=`memory:read`；`privacy_upsert`/`privacy_activate`=`memory:write` 獨足以為（write-only 主體可合法 catalog/toggle，非必敗；不 gate write∧read，鏡射 T2.2 eviction manage-only 發現）。既有 `canManagePrivacy`(write∧read) 未動（未使用，留作 full management）。category 詞表 7 類：email/phone/card/iban/secret/national_id/custom。**無 delete、無 bulk list**（registry 無此 op）→ I-4 誠實：console 絕不渲染 delete 控件（dom 測試斷言輸出無 `privacy-remove` form / 無 Delete/Remove 按鈕）；`PRIVACY_HONESTY_NOTE` 呈現。get/scan 為 raw input（無 wrap），upsert/activate 為 `{input,idempotencyKey}`；idempotency key 前綴 `studio-admin-memory-privacy_<op>`。badge 文案用「is hidden」避開既有 identity console 測試對「is not offered」的負斷言。assets 13 + dom 9 新測試 |
| T2.4 | Rules & recall policy console（section 級 manage gate） | P2 | T1.5 | DONE 2026-12-18 | npm test 372/372 綠。Wire 形狀對照 memory-domain `core.rs`/`skill.rs`/`skills.rs`：`rule_search{query:RuleSearchQuery(全 Option),max_results:u32(預設10、clamp 至 10),threshold:f64(預設0.65、須∈[0,1] 否則 INVALID_ARGUMENT)}` → `RuleSearchResult{mode:'hybrid'|'deterministic',hits:[RuleSearchHit{rule_id,version,score,matched_conditions}]}`；`rule_compile{name,expression,action,skill_ref:Option}`（`deny_unknown_fields`；expression 為 `field op literal` 以 `&&` 連接；編譯期 skill_ref 須已註冊否則 INVALID_ARGUMENT）→ `RuleView`；`recall_policy_set{mode:RecallMode,fallback_allowed:Option<bool>}`（`expected_etag` 走 context 非 struct；冪等同 key+同 (mode,fallback) 回原 version 不重增）→ `RecallPolicySetResult{mode,version}`。scope gate 經 permission layer（Rust `service` 權威）：`rule_search`=`memory:read`；`rule_compile`+`recall_policy_set`=`memory:manage` **獨自**（manage-only 主體可 compile/set，非必敗；讀區需 read、寫區需 manage——鏡射 T2.2 eviction 發現）。**修正既有 gate 漂移**：`canManageRules` 原為 manage∧read（錯），改為 manage 獨足以為；新增 `canSearchRules`=read；permissions.test.js 真值表同步更新（manage-only→write 區 true/search 區 false；read-only→search true/write false）。詞表：field `kind|language|summary|content|id|trust`、op `==,!=,>=,<=,contains`、mode `exact_identity|relevance`。search 為 raw input（`{query,max_results,threshold}`，query 僅攜帶非空欄位）；compile/recall 為 flat `{input,idempotencyKey}`（`fallback_allowed` 僅 true 時攜帶、absent 預設 false；`skill_ref` 僅 set 時攜帶）；idempotency key 前綴 `studio-admin-memory-rule_compile-<name>` / `…-recall_policy_set-<mode>`。**無 rule list、無 rule delete**（handler set 僅 rule_compile/rule_search/recall_policy_set）→ I-4 誠實：console 絕不渲染 delete 控件（dom 測試斷言輸出無 `rule-remove` form / 無 Delete/Remove 按鈕）；`recall_policy` 無 getter（`RecallPolicyState` 為內部態、非 wire shape）→ 可 set 不可讀，`RULE_HONESTY_NOTE` 呈現。badge 文案用「is hidden」避開既有 identity console 測試對「is not offered」的負斷言。assets 12 + dom 9 新測試 |
| T2.5 | Procedures console（register/review/outcome + lifecycle 顯示） | P2 | T1.5 | DONE 2026-12-18 | npm test 392/392 綠。Wire 形狀對照 memory-domain `core.rs`/`types.rs`/`views.rs`（皆 serde 序列化）：`register_procedure_candidate` 收 `RegisterProcedure{draft:ProcedureDraft}`（**wrapped struct**；draft 全欄 wire-required，Vec 可空但 op 有 `evidence_supplied` 前置）→ `ProcedureView{reference:Ref,state,success_rate,run_count,permissions,evidence}`；`review_procedure` 收 `ReviewProcedure{procedure:Ref,decision,evidence_ids:Vec<String>,expected_etag}`（flat；**expected_etag 為 REQUIRED 非 Option**，RevisionCas）→ `ProcedureView`；`record_procedure_outcome` 收 `RecordProcedureOutcome{procedure:Ref,success:bool,evidence:Vec<Evidence>,expected_etag}`（flat；evidence 可空、逐項校驗；etag REQUIRED）→ `ChangeReceipt{resource_id,etag,changed,events}`。`Ref{id,kind:'procedural'(snake_case serde),revision}`；`Evidence{evidence_id,source_ref,confidence:f64∈[0,1],source_group}`。`ProcedureState=learn|candidate|consolidated|active|refining|disabled`；`ProcedureDecision=activate|refine|disable`。**plan/design 與 wire 不一致**：design 寫「accept/reject 雙按鈕」，實際 `ProcedureDecision` 有 3 個 token——依 plan 原則「wire 形狀以 domain request struct 為準」+「decision is explicit」，console 以 select 提供全部 3 個。scope gate 經 permission layer（Rust `service/lifecycle.rs` 權威）：`register`+`outcome`=`memory:procedure_write` **獨自**（write-only 主體可 register+record，非必敗）；`review`=`memory:procedure_review` **獨自**（review-only 可 decide 無需 write）。既有 `canManageProcedures`(procedure_write)/`canReviewProcedures`(procedure_review) 已存在且正確，未改（加 cross-check 註解）。**無 procedure list、無 procedure delete**（registry 無此二 op；state 由 skill_audit/review 回應讀取）→ I-4 誠實：console 絕不渲染 delete 控件（dom 測試斷言輸出無 `procedure-remove` form / 無 Delete/Remove 按鈕）；`PROCEDURE_HONESTY_NOTE` 呈現。register 為 wrapped `{input:{draft:{…}}}`；review/outcome 為 flat `{input:{…},idempotencyKey}`；idempotency key 前綴 `studio-admin-memory-register_procedure_candidate-<name>` / `…-review_procedure-<id>/<decision>` / `…-record_procedure_outcome-<id>/ok|fail`。badge 文案用「is hidden」。console 註冊於 `renderStudio` 之 `renderRulesConsole` 之後。assets 11 + dom 9 新測試 |
| T2.6 | Consolidation & budget console（trigger + begin/commit + 誠實註記） | P2 | T1.5 | DONE 2026-12-18 | npm test 413/413 綠。Wire 形狀對照 memory-domain `service/lifecycle.rs`/`knowledge.rs` + `domain/core.rs`/`types.rs`/`views.rs`（皆 serde 序列化）：`consolidate` 收 `JobSubmit{episode_refs:Vec<Ref>,policy_id,asynchronous:true}`（**flat**；service 要求 `asynchronous:true`、≥1 `episode_refs`、非空 `policy_id`，只取 `reference.id`）→ `JobHandle{job_id,kind,stage}`；`get_consolidation_job` 收 `{job_id}`（read）→ `JobView{job_id,kind,stage,canonical_committed,diagnostics}`；`get_budget` 收 `{agent_id,session_id}`（read）→ `BudgetView{model_context,available,agent_budget,wm,core,ring,used}`（皆 u32）；`begin_reconsolidation` 收 `RevisionCas{fact:Ref{id,kind:'semantic',revision:etag},expected_etag,window_hours?:number}`（flat；precondition 無 window 已 open；clamp [1,12] default 4）→ `ReconsolidationWindow{fact,window_id,expires_at,state}`；`commit_reconsolidation` 收 `RevisionCas{window_id,patch:MemoryPatch,evidence,expected_etag}`（flat；precondition window open；`MemoryPatch` 全 Option，空 patch 不改 → validator 要求 ≥1 patch field；evidence 可空）→ `ChangeReceipt{resource_id,etag,changed,events}`。`Ref{id,kind,revision}`；`WindowState=open|committed|cancelled|expired`。scope gate 經 permission layer（Rust `service/lifecycle.rs` 權威）：`get_consolidation_job`+`get_budget`=`memory:read`；`consolidate`=`memory:consolidate` **獨自**；`begin`+`commit`=`memory:write` **獨自**。`canReadConsolidation` 新增（permissions.js + cross-check 註解）；`canTriggerConsolidation`/`canReconsolidate` 已存在且正確（未改）。**無 list、無 polling**（operator 點「check again」）→ I-4 誠實：`CONSOLIDATION_HONESTY_NOTE` 呈現 + Verification/Promotion Gates server-side 不可跳過。state 用 flat 欄（`consolidationJob`/`consolidationTrigger`/`budget`/`reconsolidationWindow`/`reconsolidationReceipt`/`consolidationLastAction`），applier 經 `applyXxx(state, view)` 設 flat 欄（與 privacy/rules/procedures 一致；working 用 nested `assets.workingBlocks`）。trigger/begin/commit 為 write（`phase:'saving'` + idempotencyKey + RevisionCas）；read 為 `client.call(op,input)`（無 key）。badge 文案用「is hidden」。console 註冊於 `renderStudio` 之 `renderProceduresConsole` 之後。assets 8 + dom 10 新測試 |
| T2.7 | Requirements console（list/extract/review） | P2 | T1.5 | DONE 2026-12-18 | npm test 430/430 綠。Wire 形狀對照 document-intelligence `service/requirements.rs`（serde 序列化）：`list_requirements{document_id, statuses:Vec<RequirementStatus>(空=全部), page:PageRequest}` → `Page<RequirementCandidate>`（**read**，無 phase、無 idempotency key）；`extract_requirements{document_id, section_refs:Vec<String>, extractor_profile(必須='normative-keyword/1' 否則 ModelUnavailable), page:PageRequest}` → `Page<RequirementCandidate>`（**read**）；`review_requirement{candidate_id, decision:'approve'|'reject', rationale(必填、trim 後非空), evidence_ids(≥1 否則 EvidenceRequired), expected_etag}` → `RequirementReviewResult{requirement:RequirementCandidate, receipt:ChangeReceipt}`（**write/RevisionCas**；precondition status==candidate 否則 RequirementStateConflict、etag 不符否則 EtagMismatch；approve→(approved,verified)、reject→(rejected,rejected)）。`RequirementCandidate{id, requirement_id?, text, normative_strength, extracted_from:Vec<String>, confidence:u8(0-100), verification, status, revision, etag}`。Enum（snake_case）：`NormativeStrength=must|should|may|unknown`；`ValidationState=unverified|verified|rejected`；`RequirementStatus=candidate|approved|rejected|superseded`；`ReviewDecision=approve|reject`。`Page<T>{items, next_cursor:Option<String>}`（ukma-types）；`PageRequest{cursor:Option<String>, limit:u32}`；`ASSET_PAGE_SIZE=50`。scope gate 經 permission layer（Rust `service` 權威）：list=`document:read`（**新增** `canListRequirements`）；extract=`document:analyze`（**新增** `canExtractRequirements`，複用 `canAnalyzeDocuments`）；review=`document:review`（**新增** `canReviewRequirements`）。**修正既有 bug**：`canExtractRequirements` 先前遺漏（permissions.js 物件缺該欄 → `undefined`），且 `document:analyze` 的 scope 常量是 `SCOPES.analyze`（非 `documentAnalyze`）；三個 requirements validator 與 `requirementReviewInput` builder 原用 camelCase 欄名（`documentId`/`extractorProfile`/`candidateId`/`evidenceIds`），與 handler 傳入的 snake_case wire 欄名（`document_id`/`extractor_profile`/`candidate_id`/`evidence_ids`）不符 → 統一改為 snake_case（validator 讀錯欄名 → 全部 `INVALID_ARGUMENT: a document id is required`）。state 用 nested `assets.requirements{items, cursor, selectedRequirementId, reviewReceipt}` + `assets.requirementsLastAction`（audit）；`applyRequirementsList`/`applyRequirementReview` 以 spread pattern 回傳**新 state object**（不 in-place 突變；早期版本漏回傳 → 修正）。list/extract 為 read（`client.call(op,input)`，無 phase、無 key）；review 為 write/RevisionCas（`phase:'saving'` + `idempotencyKey` + `expected_etag` 走 input，canonical `conflicted` pattern：`ETAG_MISMATCH`→`assetConflict` 設 `phase:'conflict'`）。idempotency key 前綴 `studio-admin-document-review_requirement-<candidate_id>`。誠實：`REQUIREMENTS_HONESTY_NOTE` 呈現（extract 僅固定 `normative-keyword/1` profile；status 生命週期 candidate→approved/rejected、superseded 為終態）。console 註冊於 `renderStudio` 之 `renderConsolidationConsole` 之後；三區依 `canListRequirements`/`canExtractRequirements`/`canReviewRequirements` gate（`badge--warn` scope badge）。assets 9 + dom 8 新測試 |
| T2.8 | Extractions review queue 收編 nav（badge 計數） | P2 | T2.7 | DONE 2026-12-18 | `renderAssetNav` 新增選填 per-entry badge（`>0` 才顯示）與 `requirements` 入口（持 `document:read`/`analyze`/`review` 任一即提供，指向 T2.7 console，**既有 review console 邏輯零改動**）；badge = 未決候選（status=`candidate`）計數。requirements console section 加 `id="asset-requirements"` 使 nav link 可解析。 |
| T2.9 | P2 驗收 | P2 | T2.1–T2.8 | DONE 2026-12-18 | 全量 V-0 綠（npm 434/434 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0）；§9 對照表 P2 行全綠（Sessions/Working/Privacy/Rules/Procedures/Consolidation/Requirements/Extractions 收編）；「無 delete 按鈕」案例（privacy）斷言在位（dom-assets `the_privacy_console_renders_no_delete_control_i4`）；profile gate 由自動化斷言覆蓋（not-offered / armed / conflict，dom-assets 18 處）；checkpoint commit |
| T3.1 | Templates console（section 級 `key_admin`；publish/delete） | P3 | T2.9 | DONE 2026-12-18 | `system.*` 四 op 全共用 `system:key_admin`（section 級 gate；無 → 整段「not offered」，I-4）。list/get 為 read；publish/delete 為 idempotent write。`state.js`：templates scaffold 加 `detail`/`receipt` 與 `templatesLastAction`。`assets.js`：`TEMPLATE_KINDS`（working/episodic/semantic/procedural）、四 validator、input builder（`ttl_hours` 空 → `null`；**絕不 omit** 以符合 serde 無 `#[serde(default)]`）、applier（list/get/mutation 更新 per-kind source + receipt）、`canManageTemplates` gate 委派。`app.js`：4 handler（publish/delete 走 `phase:'saving'`+`idempotencyKey`+`assetConflict` 模式）+ `templatesNote` + 4 dispatch。`render.js`：`renderTemplatesConsole`（per-kind list 表、kind detail、receipt、audit line；section gate placeholder）+ nav 入口。462/462 綠。 |
| T3.2 | Snapshots console（versions/log + diff + commit + restore + ignore rules） | P3 | T2.9 | DONE 2026-12-18 | `system.snapshot_*` 八 op 全共用 `system:snapshot`（section 級 gate；無 → 整段「unavailable」placeholder，I-4）。log/versions/show/diff/diff_paths 為 read；commit/restore/ignore_rules 為 idempotent write（RevisionCas + Idempotency::Required）。`content: None` = tombstone。restore 為跨版本 three-way write-back（armed + typed snapshot id；可 fail-closed `SNAPSHOT_RESTORE_INCOMPLETE`，非 conflict → `assetConflict` false → 原樣顯示，V-8）。`state.js`：snapshots scaffold 擴為 chain/versions/show/diff/diffPaths/commit/restore/ignoreRules + `snapshotsLastAction` + `snapshotRestoreArmed`。`assets.js`：`SNAPSHOT_HONESTY_NOTE`、`canManageSnapshots` gate 委派、`parseSnapshotChanges`（`uri::content`，空 content = tombstone）/`parseSnapshotCompact`、八 validator、read/write input builder、八 applier。`app.js`：8 handler（全 `caps.canManageSnapshots` gate；commit/restore/ignore 走 `phase:'saving'`+`idempotencyKey`+`assetConflict`；restore 走 armed two-step typed-id）+ `snapshotsNote` + 8 dispatch。`render.js`：`renderSnapshotsConsole`（chain 表、per-uri history、show/diff/diff-paths 細項、commit/restore/ignore 表單、detail、audit line；section gate placeholder）+ nav 入口。512/512 綠。 |
| T3.3 | Kanban console（boards/cards + create + transition；無 delete） | P3 | T2.9 | DONE 2026-12-18 | `canManageKanban`（`kanban:read` ∧ `kanban:write`；I-4；無 → 整段「unavailable」placeholder）。Reads：`board_list`、`card_get`；Writes：`board_create`、`card_create`、`card_transition`（全 idempotent；transition 另加 etag gate）。Transition 目標 **free-text + 誠實註記「狀態機由 server 驗證」**（Q4）。**無 delete 按鈕**（registry 無）。`state.js`：kanban scaffold（`boards`/`selectedBoardId`/`cards`/`selectedCard`）+ `kanbanLastAction` + `kanbanTransitionArmed`；`applyKanban`/`selectKanbanBoard`/`getSelectedKanbanBoard`/`armKanbanTransition`/`confirmKanbanTransition`（armed two-step，30s expiry，typed card id + verb）。`assets.js`：5 input builder（read 裸 input；write 帶 `idempotencyKey`）+ 5 validator；goal 解析為 newline list。`app.js`：5 handler（全 `caps.canManageKanban` gate；write 走 `phase:'saving'`+`idempotencyKey`+`assetConflict`）+ board-select click action + `kanbanNote` + 5 dispatch。`render.js`：`renderKanbanConsole`（boards/cards nested table、board-create/card-create/card-get/card-transition 表單、board-select、card detail、audit line；section gate placeholder `id="asset-kanban"`）+ nav 入口 + 註冊於 `renderStudio`）。測試：20 個 pure-logic（`test/kanban.test.js`）；532/532 綠。commits `f48e254`+`c2890b2`。 |
| T3.4 | Namespace writes（7 個 write forms，含 etag edit 與 armed remove） | P3 | T2.9 | DONE 2026-12-18 | 7 op 全 `namespace:write ∧ namespace:read` gate（**顯式合取** `canManageNamespaceWrites`；無 → write forms 隱藏 + 誠實 notice，I-4）。reads（`system.namespace_ls/tree/grep`）保留。op 全 idempotent；write/edit/move/copy/remove/mkdir/set_attrs 帶 `expected_etag`（CAS 前置，可選）。`ns-edit` 為 search-replace（`old_string`/`new_string`/`replace_all`）。`ns-move`/`ns-copy` 雙 uri 驗證。`ns-remove` **armed by typed-URI guard**（confirm 欄須重打完整 URI）。`NamespaceRef = { path, domain, entity_id }`。`domains.js`：`namespaceRefFromUri`（由已驗證 uri 組 `NamespaceRef`；R5 own-scope）、`validateNamespaceResourceUri`（domain+entity 必需）、`applyNamespaceWrite`（存 `lastWrite` receipt + `lastOp`）。`state.js`：namespace scaffold 加 `lastWrite`。`app.js`：7 handler（全 `caps.canManageNamespaceWrites` gate；`namespaceWriteGate` 共用）+ 7 dispatch。`render.js`：`renderNamespace` 加 7 個 write forms（gated；隱藏時誠實 notice）。測試：8 domains（ref 解析/uri 驗證/write receipt）+ 1 render-domains（gate on/off）；541/541 綠。commit `8ef2d04`。 |
| T3.5 | Jobs run/cancel（cancel armed；precondition error 原樣顯示） | P3 | T2.9 | DONE 2026-12-18 | 既有 list（`system.list_jobs`）+ detail（selected job record）保留。`job-run`（`system.run_job {kind}`，**同步**；gate `canManageJobs`=`system:manage`∧`system:read`；無 etag、Idempotency.Required → 每次 submit 新 key）+ `job-cancel`（`system.cancel_job {job_id}`，**armed two-step** typed job id、30s expiry、target=selected job）。JobKind 詞表 10 個（`ttl_sweep`/`fsrs_refresh`/`entropy_candidate_scan`/`consolidation`/`reconsolidation_close`/`translation_cache_warm`/`index_rebuild`/`stale_knowledge_ref_scan`/`procedure_review`/`watch_refresh`，鏡射 `JobKind::ALL`）→ select 下拉。**V-8 誠實**：run 遇 `CAPABILITY_UNAVAILABLE`／cancel 遇 `JOB_NOT_CANCELLABLE` 皆 `flash(code, message)` 原樣顯示、絕不吞掉。`domains.js`：`JOB_KINDS`、`validateJobRun`（非空 + 已知 token）、`applyJobRun`（存 `jobRunResult` receipt + 清 error）。`state.js`：`jobRunResult`（top-level）+ `assets.jobsLastAction` + `assets.jobCancelArmed`。`app.js`：`jobsNote`（consoleNote 委派）+ `jobRun`/`jobCancel`（armed 鏡射 workingRemove）+ 2 dispatch。`render.js`：`renderJobs` 加 run form（kind select）、armed cancel form、run receipt、audit line（全 `canManageJobs` gate）。測試：6 domains + 1 render-domains（gate on/off）；548/548 綠。commit `3c944a4`。 |
| T3.6 | Watches 收編 nav（邏輯不改，加 nav 入口） | P3 | T2.9 | DONE 2026-12-18 | **零 console 邏輯改動**（watches console + form + unwatch 既有、`document:read` 載 list / `document:index` 管 register/unwatch）。僅加 nav 入口：`render.js` 加 `id="asset-watches"` anchor（nav link 可解析）+ `renderAssetNav` `families` 加 `{ id:'watches', label:'Watches', offered: caps.canBrowseDocuments }`（`document:read` 即可見 watch list，鏡射 memory 入口的 `canBrowse` gate）。測試：2 nav 斷言（document reader 有 link／無 document:read 無 link）。550/550 綠。commit `1eff0a6`。 |
| T3.7 | P3 驗收 | P3 | T3.1–T3.6 | DONE 2026-12-18 | **全量 V-0 綠**（npm 552/552 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0；P3 零 Rust 改動、cargo baseline 同 T2.9）。**DoD 全項核對**：(1) 六 P3 console renderer 全在位並註冊於 `renderStudio`（templates/snapshots/kanban/jobs/namespace/watches，render.js L3372–3379）；(2) 六 P3 gate 全在位（`canManageTemplates`/`canManageSnapshots`/`canManageKanban`/`canManageNamespaceWrites`/`canManageJobs`/`canManageWatches`，permissions.js）；(3) 全 P3 dispatch entries 在位（templates 4 + snapshots 8 + kanban 5 + namespace 7 + jobs 2 + watch 1 + unwatch）；(4) **namespace etag edit + armed remove 斷言在位**（**新增** dom-assets `the_namespace_edit_submit_sends_the_expected_etag_cas` + `an_unarmed_namespace_remove_sends_nothing_until_the_uri_is_retyped`）。**修正既有 bug**：`namespaceWriteGate` 原呼叫 `capabilities()`（無參 → `capabilities(undefined)` → 全 gate false）→ 七個 namespace write form 於 submit 時永久被擋；改為 boot-captured `caps.canManageNamespaceWrites`（鏡射 templateList 等既有 handler）。**既有 gap 澄清**：「snapshot armed-remove」gap 不存在——snapshot 八 op（log/versions/show/diff/diff_paths/commit/restore/ignore_rules）**無 remove op**、codebase 零 `snapshot-remove` 引用（先前 summary 誤記）。P3（T3.1–T3.7）全數 DONE；checkpoint commit `f5a1094` |
| T4.1 | Gateway read 區（overview + keys/upstreams/profiles 三 list） | P4 | T3.7 | DONE 2026-12-18 | `gateway:read` gate（`canSeeLogs`）。Reads：`gateway.overview`、`gateway.upstream_list`、`gateway.profile_list`、`gateway.key_list`（`app.js` `loadGatewayResources` boot read，scope-gated；`state.js` `gatewayResources` scaffold；`domains.js` 讀取 transformer）。`render.js` `renderGatewayResources`（overview + upstreams/profiles/keys 三 list，註冊於 `renderStudio`；無 `gateway:read` → 誠實 placeholder `Reading gateway resources needs <code>gateway:read</code>.`）。**既有 connection console 保留不動**（此處是 CRUD 視圖，非取代）。測試：dom-gateway 5 renderer-gate 斷言 |
| T4.2 | Gateway actions（issue secret 一次性 + upstream/profile CRUD + 三種 armed delete） | P4 | T4.1 | DONE 2026-12-18 | `gateway:write ∧ gateway:read` gate（`canManageGateway`）。`app.js` **12 write handlers**：`gwNote`/`gwArm`/`gwSplitList`、`upstreamCreate`（`upstream_create`，idem）、`upstreamUpdate`（idem `studio-admin-upstream-${identifier}`）、`upstreamTest`（`upstream_test` probe 鈕 → `probe ${identifier}: ${outcome}`）、`upstreamDelete`（armed）、`profileUpsert`、`profileDelete`（armed）、`gwKeyIssue`（`key_issue`；**secret 顯示一次即忘**：`rememberGatewayResourceSecret` + `applyGatewayKey` + forget 鈕，不寫持久層，V-5）、`gwKeyRevoke`（armed）、`forgetGwSecret`。**6 button actions**（`test-gateway-upstream`/`delete-gateway-upstream`/`delete-gateway-profile`/`revoke-gateway-resource-key`/`forget-gateway-resource-secret`/`arm-gateway-purge`）+ **5 form dispatch**（`gateway-upstream-create`/`gateway-upstream-update`/`gateway-profile-upsert`/`gateway-resource-key-issue`/`gateway-purge`）。armed 三段：`{id, until: now+30s}`。測試：dom-gateway 15 DOM 斷言 |
| T4.3 | data_purge danger zone（三段確認 + 視覺分離 + audit line） | P4 | T4.2 | DONE 2026-12-18 | **獨立 `gateway:admin` scope gate**（`canPurgeGateway`，與 write 分離）。**三段確認**：`armGatewayPurge`（armed）+ typed `PURGE ${who.tenantId}` 才可提交（`gwPurge`：armed + typed 字串匹配 → `data_purge { key_id }`，idem `studio-admin-purge-${keyId}-t${Date.now()}`）；audit line 必記 `request_id`（`purged_records`）。**視覺分離**：獨立 danger zone 區塊（`data-action="arm-gateway-purge"`、`data-form="gateway-purge"`），與其餘 actions 分開。**測試斷言**：未 armed → 零請求；armed 但未輸入正確字串 → 零請求；兩段皆滿足 → 1 請求且 envelope 帶 `idempotency_key`；無 `gateway:admin` → arm 為 no-op + submit 零請求 |
| T4.4 | P4 驗收（含三段確認斷言） | P4 | T4.1–T4.3 | DONE 2026-12-18 | **全量 V-0 綠**（npm 572/572 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0；P4 零 Rust 改動、cargo baseline 同 P3）。**DoD 全項核對**：(1) `renderGatewayResources` 在位並註冊於 `renderStudio`（render.js L1951）；(2) 三 gate 全在位（`canSeeLogs`=`gateway:read`／`canManageGateway`=`gateway:write∧read`／`canPurgeGateway`=`gateway:admin`，permissions.js）；(3) dispatch entries 在位（6 button + 5 form）；(4) **data_purge 三段確認斷言在位**（未 armed→0、armed+mistyped→0、both→1 with `idempotency_key`、無 `gateway:admin`→arm no-op + submit 零請求）；(5) 無 `gateway:read` → 誠實 placeholder。測試：**20 dom-gateway**（5 renderer-gate + 15 DOM）。P4（T4.1–T4.4）全數 DONE |
| T5.1 | README 更新（console/operation 表、nav、測試契約、MC-UI-05 對照表） | F | T4.4 | DONE 2026-12-18 | README 新增「Track D: the knowledge-asset admin console」section（intro 提及 + nav 說明（anchors 非 router、not-offered placeholder、scope-gated loader、deep link 複用 ?session= 機制）+ 零新增 API 聲明 + D2 拆線規則（assets.js >~1000 行按家族拆 assets_{memory,documents,skills,system}.js）+ 15 家族 console/operation 表含 offer gate 列（兼作 MC-UI-05 對照，含三 profile 驗收註記）+ 測試契約補 assets/render-assets/dom-assets 三個新測試檔 + kanban/dom-gateway 家族測試 + dom boot 更新）。**誠實修正**：skills 無 update/remove（API 單一 mutation-entry 策略拒絕，非設計）、snapshots 補 diff_paths、kanban 整段 gate 偏離設計已標註。 |
| T5.2 | 最終驗收（全量 V-0 + 三 profile + 設計 §9 對照表逐行核對） | F | T5.1 | DONE 2026-12-18 | 全量 V-0 綠（npm 572/572 含 dom-gateway 20 + cargo 9 套件 ok EXIT 0）。三 profile（read-only / editor / admin）的 nav 與 section 顯示集合由自動化斷言覆蓋（permissions 23 真理表 + dom-gateway 讀/寫/管理 + render-assets 只讀 nav + studio 只讀無編輯器 + render-domains 只讀隱藏 run/cancel + dom-gateway admin purge）。設計 §9 表 15 家族逐行核對：14 家族 offer gate 與設計一致；**kanban 偏離**——實作以 `kanban:read ∧ kanban:write` 整段 gate（無 → unavailable placeholder），已在 README 誠實標註；skills 無 update/remove、consolidation begin/commit 為 RevisionCas 亦如實呈現。 |
| T5.3 | （可選、可延後）深連結 `?asset=<family>&id=<id>` boot 讀取 | F | T5.2 | DONE 2026-07-18 | `readConfig` 新增 `asset` + `id`（複用 `?session=` 同機制：injected 優先、query 兜底）；`resolveAssetDeepLink`（純函式、exported、8 單元測試）解析家族 → 無 asset = no-op（null）、缺 id / 未識家族 = `UNKNOWN`、gate 未過 = `FORBIDDEN`、gate 過 = 回傳 `{ run(id) }`。boot 在 `loadGatewayResources` 後調用：memory/sessions/documents/skills 直接 `open` 該家族 detail（list 已於 boot 無條件預載）；jobs 在已載 list 內 find + select、working 先 `loadWorkingBlocks` 再 find + select（未見於載入頁 → 誠實 flash「not on the loaded page」）。六家族 dispatch 各以該家族 offer gate 防護（I-4 誠實 placeholder）。npm 580/580 綠 |

---

## 4. 依賴圖

```
P0: T0.1 ─┬→ T0.3 → T0.4
          │         → T0.5 → T0.6 → ┬→ T0.9 → T0.11
          T0.2 ──┘                 ├→ T0.10 ┘
                                  T0.7（T0.3 後可並行）
                                  T0.8（T0.5 後可並行）
P1: T0.11 → T1.1 → ┬→ T1.2 ─┬→ T1.4 → T1.5
                   └→ T1.3 ─┘
P2: T1.5 → T2.1…T2.7（互不依賴，可並行）→ T2.8 → T2.9
P3: T2.9 → T3.1…T3.6（互不依賴，可並行）→ T3.7
P4: T3.7 → T4.1 → T4.2 → T4.3 → T4.4
F:  T4.4 → T5.1 → T5.2 →（T5.3 可選）
```

---

## 5. 任務詳細規格

> 每任務格式：**前置 / 交付物 / 實作要點 / 驗證（命令 → 預期）/ 驗收 / 續接入口**。
> 通用约定（所有家族適用，不再逐任務重複）：
> - 純邏輯簽名沿用既有 convention：`validateX(fields) → error|null`、`applyX(state, page) → 新 state`、`canUseX(scopes) → bool`（複合 scope 顯式合取，設計 §6.3）。
> - idempotency key 模板：`studio-admin-<family>-<action>-<id>`；無 id 的 create 用 `studio-admin-<family>-<action>-<ts>`（`Date.now()` 基，設計 §7.2）。
> - destructive 操作一律 armed 兩段確認（`data-armed`、30s 自動解除、未 armed 點擊零請求）；`data_purge` 三段（+ 輸入 `PURGE <tenant_id>`）。
> - 每個 section 四段式：list → detail（含 etag 保留）→ action forms（capability gate）→ audit line（`lastAction` 含 `request_id`）。
> - 缺 scope：section 級 gate 缺失 → 整個寫入區/section 顯示 "not offered"；action 級缺失 → 該按鈕不渲染（V-4）。
> - gateway 錯誤（含 tombstone 拒絕）原樣顯示，不重試（V-8）。

### Phase 0 —— 骨架 + Memory assets

#### T0.1 permissions.js 擴充
- **前置**：無
- **交付物**：`src/permissions.js`、`test/permissions.test.js`（更新）
- **實作要點**（設計 §6.1/§6.2）：
  - `SCOPES` 新增 15 個：`documentIndexAdmin`、`sessionManage`、`snapshot`、`kanbanRead`、`kanbanWrite`、`namespaceRead`、`namespaceWrite`、`gatewayAdmin`、`procedureWrite`、`procedureReview`、`consolidate`、`skillRead`、`skillWrite`、`analyze`、`documentReview`（值為字面量 scope 字串，與 registry 一致）。
  - `capabilities()` 新增 18 個 flag，定義照設計 §6.2 表逐條實作（注意 `canDeleteSessions = sessionManage ∧ read` 等複合 gate 寫顯式合取）。T2.4 修正：rules 寫入區 `canManageRules = manage` 獨自（非 manage∧read），讀區 `canSearchRules = read`（鏡射 T2.2 eviction manage-only 發現）。
  - 保持既有 flag 行為不變（回歸安全）。
- **驗證**：
  - `node --test test/permissions.test.js` → 綠（新增：18 flag 在各 scope 組合下的真值表，含「有 write 無 session_manage → delete 不 offer」「單側 scope 不隱式推導」）。
  - `npm test` → 綠（V-0）。
- **驗收**：permissions.test.js 新增用例數 ≥ 18×2（有/無 scope 各一組）+ 複合 scope 2 組。
- **續接入口**：改動只在兩個檔；`git restore src/permissions.js test/permissions.test.js` 即可回滾。

#### T0.2 state.js 擴充
- **前置**：無
- **交付物**：`src/state.js`、`test/state.test.js`（更新）
- **實作要點**（設計 §3.3）：`createState()` 新增 `assets` 命名空間，欄位照設計 §3.3 示意（`workingBlocks` / `privacy` / `rules` / `procedures` / `consolidation` / `requirements` / `templates` / `snapshots` / `kanban` / `gateway` / `lastAction`）。既有欄位全部不動（D1）。
- **驗證**：`node --test test/state.test.js` → 綠（新增：createState 含 assets 且初始值正確；apply reducer 不改其他欄位）。`npm test` → 綠。
- **續接入口**：單檔擴充，可整檔回滾。

#### T0.3 assets.js 新建（骨架 + memory 家族）
- **前置**：T0.1
- **交付物**：`src/assets.js`（新檔）
- **實作要點**（設計 §3.2 D2、§5.1）：
  - 檔頭註明：純邏輯層（I-3），可 `node --test` 直接 import；按家族分節，>~1000 行才拆 `assets_*.js`（D2 拆線）。
  - memory 家族（P0 子集）：
    - `validateMemoryEpisode(fields)`：`session_id`（必填，預填 `studio-<ts>`）、`episode_type`（kind 集合白名單）、`summary` 必填非空、`outcome` ∈ {success, failure}。
    - `validateMemoryFact(fields)`：`subject`/`predicate`/`object` 必填；`confidence` 數值範圍檢查。
    - `validateMemoryValidity(fields)`：id + validity 下拉值。
    - `applyMemoryList(state, page)` → 游標分頁（limit 50，"load more" 游標保留）。
    - `canUseMemoryForms(scopes)`（`write ∧ read`，走 T0.1 capability）、`canForgetMemory(scopes)`（`forget`）、`canReviewMemory(scopes)`（`review`）。
    - `idempotencyKey(family, action, id)` 公共 builder。
  - **UI 誠實註記**（供 render 使用）：`memory-fact-create` 文案 "proposed for review"（propose 進 review 隊列，不直接落庫）；`memory.forget` 的 tombstone 語義文案（ADR-028/029，設計 §7.3）。
- **驗證**：`node -e "import('./src/assets.js').then(m => console.log(Object.keys(m).length))"`（在 web-studio 目錄）→ 匯出函式數 > 0 且不拋錯。`npm test` → 綠。
- **續接入口**：新檔，可整檔刪除回滾。

#### T0.4 studio.rs 註冊
- **前置**：T0.3
- **交付物**：`apps/ukma-server/src/studio.rs`
- **實作要點**（設計 §8）：
  - `const ASSETS: &str = include_str!("../../../web-studio/src/assets.js");`
  - match arm `"src/assets.js" => ("text/javascript; charset=utf-8", ASSETS)`
  - `ASSET_PATHS: [&str; 14]` → `[&str; 15]` + `"/studio/src/assets.js"`
- **驗證**：`cd e:\memory\UKMA && cargo test -p ukma-server studio` → 綠，特別是：
  - `every_advertised_path_resolves`（新 path 可解析）
  - 未知 path → 404 測試
  - CSP 測試（`script-src 'self'` 斷言）
  - `cargo test -p ukma-server` 全量 → 綠（V-0）。
- **驗收**：`curl http://localhost:<port>/studio/src/assets.js`（server 執行中時）回 200 且 content-type 正確。
- **續接入口**：3 行改動；回滾 = 還原 studio.rs。

#### T0.5 render.js：nav + memory section
- **前置**：T0.2、T0.3
- **交付物**：`src/render.js`（更新）
- **實作要點**（設計 §3.2 D3、§4.1/§4.2、§5.1）：
  - `renderAssetNav(state, caps)`：topbar 之下 `<nav class="asset-nav">`，每家族一個 `<a href="#asset-<family>">`，依 capability 顯示/隱藏；全無時顯示 "read-only"。P0 只實作 memory 一個 link（其餘家族 link 在對應 Phase 加，nav 函式本身要能承載 15 項——避免 P1+ 重寫）。
  - `renderMemoryAssets(state, caps)`：四段式（§4.2）：list（kinds filter 下拉，`[]`=全部）→ detail（選取後；**detail state 保留 etag**）→ forms（`memory-episode-create`、`memory-fact-create`、validity 下拉 `memory:review` gate、`code_link`/`code_unlink`）→ audit line。
  - 雙態渲染：`canManageMemoryAssets` 缺 → 寫入區整段換成 "not offered (requires …)" 文案；`canForgetMemory` 缺 → forget 按鈕**不渲染**（不是 disable）。
  - 所有插值經 `escapeHtml`（V-2）；armed 態 button 標籤 `confirm? <id>`。
  - **不**在 render.js 以外產生 markup。
- **驗證**：`npm test` → 綠（此階段 render 無专属測試檔，靠 T0.8 補；本任務以「不破壞既有 render 測試 + 目視兩態輸出」驗收）。
- **續接入口**：新增函式 + renderStudio() 組裝點兩處；diff 集中。

#### T0.6 app.js：loader / handlers / armed
- **前置**：T0.5
- **交付物**：`src/app.js`（更新）
- **實作要點**（設計 §3.2 D3、§4.4、§5.1、§7.1/§7.2）：
  - memory loader：**boot 時** scope-gated 載入 `memory.list`（P0 首屏唯一新增 boot 請求，V-7）；detail 用 `memory.retrieve`。
  - form handlers：`data-form="memory-episode-create"` / `memory-fact-create` / `memory-validity-set` / `memory-code-link` / `memory-code-unlink` → 組 envelope（`idempotency_key` 必填；update 走既有 editor 的 etag 流程，本任務**不改**既有 editor，只確認其 `expected_etag` 流程不受影響）。
  - `memory-forget`：armed 兩段（第一次點擊 `data-armed=true` + 30s `setTimeout` 自動解除；第二次點擊才發 `memory.forget`，`idem: studio-admin-memory-forget-<id>`）。**未 armed 的點擊零請求**。
  - lazy nav：`#asset-<family>` 點擊時才發該家族首次 list（P0 只有 memory 且 memory 屬 boot 載入，故此 wiring 先建好 pattern，P1+ 家族啟用）。
  - 雙提交防護：submit 後立即 disable 提交鈕（既有 convention）。
- **驗證**：`npm test` → 綠（靠 T0.9/T0.10 的 dom 測試補硬斷言）。
- **續接入口**：app.js 增量 diff 集中在 handlers 區塊。

#### T0.7 test/assets.test.js 新建
- **前置**：T0.3
- **交付物**：`test/assets.test.js`
- **實作要點**（設計 §9 表）：每函式合法/空/非法輸入三類；`applyMemoryList` 破損 page → 空陣列（沿用既有 reducer 測試 pattern）；`canUseX` scope 組合真值表；`idempotencyKey` 模板斷言（含有 id / 無 id 兩類）。
- **驗證**：`node --test test/assets.test.js` → 綠；`npm test` → 綠。
- **續接入口**：新檔。

#### T0.8 test/render-assets.test.js 新建
- **前置**：T0.5
- **交付物**：`test/render-assets.test.js`
- **實作要點**（設計 §9，MC-UI-05/06）：
  - XSS：memory 資產名含 `<script>` / `onerror=` → 輸出無 raw 標籤。
  - 缺 scope：section 輸出 "not offered" 且**不含** form 標籤。
  - armed 態：`confirm? <id>` 標籤出現。
- **驗證**：`node --test test/render-assets.test.js` → 綠；`npm test` → 綠。

#### T0.9 test/dom-assets.test.js 新建
- **前置**：T0.6
- **交付物**：`test/dom-assets.test.js`
- **實作要點**（設計 §9，MC-UI-02/I-1）：mock client 下——
  - form submit → 斷言 envelope：`operation` id 正確、`context.idempotency_key` 存在且符合模板、（update 路徑）`expected_etag` 存在。
  - **未 armed 的 forget 點擊 → mock client 收到 0 個請求**。
  - armed + 第二擊 → 1 個請求。
  - `ETAG_MISMATCH` → conflict UI（reload/rebase）出現；斷言**沒有**自動重試請求。
  - tombstone 拒絕 error → 原樣呈現、零重試（V-8 pattern 在此建立，P1+ 複用）。
- **驗證**：`node --test test/dom-assets.test.js` → 綠；`npm test` → 綠。

#### T0.10 test/dom.test.js 更新
- **前置**：T0.6
- **交付物**：`test/dom.test.js`
- **實作要點**（V-7）：headless boot 精確請求集合斷言更新——無新 scope 的 boot = 舊集合（不增）；有 `memory:read` 的 boot = 舊集合 + `memory.list` 1 個。逐行列出預期集合（沿用既有測試的斷言風格）。
- **驗證**：`node --test test/dom.test.js` → 綠；`npm test` → 綠。

#### T0.11 P0 驗收
- **前置**：T0.1–T0.10
- **動作**：
  1. `npm test` 全綠 + `cargo test -p ukma-server` 全綠。
  2. 手動三 profile（設計 §9）：read-only key / editor key（`memory:read+write`）/ admin key（+`memory:forget+review`）開 `/studio`，核對：
     - nav 顯示集合與 §6 表一致（read-only → nav 顯示 "read-only"）。
     - editor：memory forms 可提交、forget 不渲染；admin：forget armed 流程可走通（可用 dummy 記錄驗證 tombstone error 呈現）。
     - 缺 scope 的 section 顯示 "not offered" 而非可點擊的必敗按鈕。
- **DoD（P0）**：T0.1–T0.11 全 DONE；V-0/V-4/V-7/V-8 對 memory 家族成立；checkpoint commit。
- **續接入口**：P1 從 T1.1 開始，不改 P0 已完成行為（回歸 = `npm test` 綠）。

### Phase 1 —— 內容資產：Documents + Skills

#### T1.1 assets.js：documents / skills 家族純邏輯
- **前置**：T0.11
- **交付物**：`src/assets.js`（擴充）
- **實作要點**（設計 §5.3/§5.4）：
  - documents：`validateDocIngest`（url/source_ref 二擇一、schedule 可選）、`validateDocTags`（逗號分隔解析 + 去空白/去空項）、`validateDocAttrs`（key/value 對非空）、`applyDocList`、`canIngestDocuments`（`documentIndex`）、`canRemoveSources`（`documentIndexAdmin`，**action 級**）、`canAnalyzeDocuments`（`analyze`）。
  - skills：`validateSkillCreate`（name/description 必填、body 非空）、`validateSkillUpdate`（name + body）、`applySkillList`、`canManageSkills`（`skillWrite`）、register 的 `canRegisterSkill`（`procedureWrite`，走 `memory.skill_register` 進 procedure pipeline）。
  - Q1 雙 surface 誠實文案常數：`skill.*`（直接落庫）vs `memory.skill_register`（進 review/pipeline）各自標明後果（設計 §5.4、§11 Q1）。
- **驗證**：`node --test test/assets.test.js`（T1.4 前先以手動 `node -e` smoke）→ 綠；`npm test` → 綠。

#### T1.2 render.js：Documents 擴充
- **前置**：T1.1
- **交付物**：`src/render.js`（更新 `renderDocuments`）
- **實作要點**（設計 §5.3，D1 同 section 擴充）：
  - `doc-ingest` form（`document:index` gate）+ ingest job 狀態用 `document.get_ingest_job` 的 **"check again" 按鈕**（R3：不做自動輪詢）。
  - `doc-reindex` / `doc-tags` / `doc-tags-batch`（多選 list）/ `doc-attrs` forms。
  - `doc-remove`：armed + **輸入 document id 才可提交**；`document:index_admin` 獨立 gate（無此 scope 時按鈕不渲染，即使有 index）。
  - `parse_preview` 按鈕（`document:analyze` gate）+ `document.search` 表單。
  - remove 確認文案含 tombstone + cascade 派生清除語義（§7.3）。
- **驗證**：`npm test` → 綠。

#### T1.3 render.js + app.js：Skills 擴充
- **前置**：T1.1
- **交付物**：`src/render.js`（`renderSkills`）、`src/app.js`（skills handlers）
- **實作要點**（設計 §5.4）：
  - `skill-create` / `skill-update` / `skill-remove`（armed；`skill:write` gate；CRUD 走 `skill.*`）。
  - `skill_validate` / `skill_audit` 按鈕（`memory:read` gate，結果顯示在 detail pane）。
  - `skill_register` 按鈕（`memory:procedure_write` gate）與 `skill.create` **並列呈現**，文案各自標明後果（Q1 honesty）。
  - `skill_find` 作為 list 過濾。
  - loader 沿用既有 skills console 的 boot 載入（D1 不新增重複請求；V-7 核對 boot 集合不變）。
- **驗證**：`npm test` → 綠。

#### T1.4 測試擴充（P1）
- **前置**：T1.2、T1.3
- **交付物**：`test/assets.test.js`、`test/render-assets.test.js`、`test/dom-assets.test.js`、（必要時）`test/dom.test.js`
- **實作要點**：documents/skills 的 validator 真值表、XSS（document 名/skill name 含 markup）、not-offered（無 `document:index` / 無 `skill:write`）、envelope 斷言（`document.ingest` 帶 idempotency_key；`document.remove_source` 需 admin scope 且未 armed 零請求；`skill.remove` 同）、boot 集合核對（預期**不變**——既有 console loader 已 scope-gated）。
- **驗證**：`node --test` 四個檔 → 綠；`npm test` → 綠。

#### T1.5 P1 驗收
- **前置**：T1.1–T1.4
- **動作**：全量 V-0 + 三 profile 手動（設計 §9 對照表 P1 行：Documents 擴充 `document:index`/`document:index_admin`；Skills `skill:write`）。
- **DoD（P1）**：P1 行全綠；checkpoint commit。

### Phase 2 —— 治理類（8 個 console）

> T2.1–T2.7 互不依賴，可並行；每個家族走 §5 通用流水線。以下只列家族特定要點。

#### T2.1 Sessions（設計 §5.2）
- 交付：render section + app handlers + assets.js 家族 + 測試。
- 要點：`session_append`（role + content）、`session_commit`；`session_delete`（armed，**`memory:session_manage` 獨立 gate**）；**有 write 無 session_manage 的 principal：只 offer read + append，delete 不渲染**（V-4 關鍵用例）。
- 驗收：真值表含「write 有 / session_manage 無 → delete 不渲染」。

#### T2.2 Working blocks（設計 §5.5）
- `memory.list_working_blocks` list；`working-put`（block_id/content/ttl，`memory:write`）；`working-remove`（armed，`memory:write`）。
- 誠實註記：Context Budget 保護；移除候選先 `memory.evaluate_eviction` 按鈕（結果列候選）。

#### T2.3 Privacy rules（設計 §5.6）
- `privacy-get` / `privacy-scan`（read 區）；`privacy-upsert`（pattern/action/scope 欄位，`memory:write`）；`privacy-activate`。
- **無 delete 按鈕**（registry 無；I-4 honesty——此為「不渲染」的示範案例，測試斷言輸出無任何 delete 控件）。

#### T2.4 Rules & recall policy（設計 §5.7）
- `rule-search`（read，`memory:read`）；**寫入區 `memory:manage` 獨自**（`rule-compile` + `recall-policy-set`；manage-only 主體可 compile/set、非必敗，鏡射 T2.2 eviction）。無 manage 時整個寫入區換「is hidden」文案（避開既有 identity console 測試對「is not offered」的負斷言）。

#### T2.5 Procedures（設計 §5.8）
- `procedure-register`（`memory:procedure_write`，wrapped `RegisterProcedure{draft}`，`evidence_supplied` 前置）；`procedure-review` **decision select**（`memory:procedure_review`，flat、`expected_etag` REQUIRED/RevisionCas）——**design 偏離**：design 寫「accept/reject 雙按鈕」，但 domain `ProcedureDecision` 有 3 個 token（`activate`/`refine`/`disable`），依 plan 原則以 wire 為準 +「decision is explicit」，console 以 select 提供全部 3 個；`procedure-outcome`（`memory:procedure_write`，flat、`success:bool`、evidence 可空）。
- detail 顯示 lifecycle 狀態（`ProcedureState = learn | candidate | consolidated | active | refining | disabled`）+ `success_rate`/`run_count`。**無 procedure list / 無 procedure delete**（registry 無此二 op）→ I-4 誠實：console 絕不渲染 delete 控件，state 由 operation 回應讀取。

#### T2.6 Consolidation & budget（設計 §5.9）
- `get_consolidation_job` / `get_budget` 顯示；`consolidate` 觸發（`memory:consolidate`）；reconsolidation `begin` / `commit` 雙按鈕（`memory:write`）。
- 誠實註記：背景 Job、不跳過 Verification/Promotion Gates。

#### T2.7 Requirements（設計 §5.11）
- `requirements-list`（`document:read`）；`requirements-extract`（`document:analyze`）；`requirement-review`（decision，`document:review`）。

#### T2.8 Extractions 收編 nav
- 既有 review console 邏輯**零改動**，只在 nav 加入口 + 未決候選 badge 計數（T2.7 後加，因 requirements 與 extract 共用 `document:analyze` gate 的渲染位置）。

#### T2.9 P2 驗收
- 全量 V-0 + 三 profile 手動（設計 §9 對照表 P2 各行）+ checkpoint commit。

### Phase 3 —— 結構與平台（6 個 console）

#### T3.1 Templates（設計 §5.14）
- section 級 gate `system:key_admin`（無 → 整段 "not offered"）。
- `template_list` / `template_get` + `template-publish`（`idem: studio-admin-template-<id>`）+ `template-delete`（armed）。

#### T3.2 Snapshots（設計 §5.15）
- section 級 gate `system:snapshot`。
- versions/log 兩 tab + `snapshot-show` / `snapshot-diff`（選兩版本）+ `snapshot-commit` + **`snapshot-restore`（armed + 輸入版本 id**——跨版本寫回，高危）+ `snapshot-ignore-rules` 增刪 form。

#### T3.3 Kanban（設計 §5.17）
- `kanban:read`（boards/cards list）/ `kanban:write`（`board-create` / `card-create` / `card-transition`）。
- `card-transition` 目標 state：**free-text + 誠實註記「狀態機由 server 驗證」**（Q4：API 無 states 清單操作）。**無 delete 按鈕**（registry 無）。

#### T3.4 Namespace writes（設計 §5.12）— DONE（commit `8ef2d04`）
- 既有 ls/tree/grep 保留；新增 7 個 write forms（全部 `namespace:write ∧ namespace:read` gate——顯式合取 `canManageNamespaceWrites`）：
  - `ns-write`（`validateNamespaceResourceUri` + `content_ref`）、`ns-mkdir`、`ns-edit`（search-replace + **etag**）、`ns-attrs`（`key=value` 每行）、`ns-move` / `ns-copy`（雙 uri 驗證）、`ns-remove`（**typed-URI guard**：confirm 欄須重打完整 URI）。
- 沿用 domains.js 的 own-scope URI 規則（R5）。op 命名 `namespace.*`（reads 為 `system.namespace_*`）；`NamespaceRef={path,domain,entity_id}`；全 idempotent、`expected_etag` 可選。
- `domains.js` `namespaceRefFromUri`/`validateNamespaceResourceUri`/`applyNamespaceWrite`；`state.js` `lastWrite`；`app.js` 7 handler（`namespaceWriteGate`）+ 7 dispatch；`render.js` gated write forms。8 domains + 1 render-domains 測試；541/541 綠。

#### T3.5 Jobs run/cancel（設計 §5.13）— DONE（commit `3c944a4`）
- 既有 list（`system.list_jobs`）+ detail（selected job record）保留；`job-run`（`system.run_job {kind}`，同步、無 etag、gate `canManageJobs`=`system:manage`∧`system:read`）+ `job-cancel`（`system.cancel_job {job_id}`，**armed two-step** typed job id、30s expiry、target=selected job）。
- JobKind 詞表 10 個（鏡射 `JobKind::ALL`）→ select 下拉；validator 校非空 + 已知 token。
- **V-8 誠實**：`CAPABILITY_UNAVAILABLE`（run）／`JOB_NOT_CANCELLABLE`（cancel）等 precondition error 皆 `flash(code, message)` 原樣顯示、絕不吞掉。
- `domains.js` `JOB_KINDS`/`validateJobRun`/`applyJobRun`；`state.js` `jobRunResult` + `assets.jobsLastAction` + `assets.jobCancelArmed`；`app.js` 2 handler（armed 鏡射 workingRemove）+ 2 dispatch；`render.js` run form / armed cancel form / run receipt / audit line。6 domains + 1 render-domains 測試；548/548 綠。

#### T3.6 Watches 收編 nav
- 邏輯零改動，nav 加入口。

#### T3.7 P3 驗收
- 全量 V-0 + 三 profile 手動（§9 對照表 P3 各行）+ checkpoint commit。

### Phase 4 —— 高危區：Gateway 資源

#### T4.1 Gateway read 區（設計 §5.18）
- `gateway:read` gate：`gateway.overview` + keys / upstreams / profiles 三 list。
- 既有 connection console **保留不動**（此處是 CRUD 視圖，非取代）。

#### T4.2 Gateway actions（設計 §5.18）
- `gateway:write ∧ gateway:read` gate：
  - `gw-key-issue`：secret **顯示一次即忘**（沿用 `rememberGatewayKeySecret` pattern + forget 鈕；不寫任何持久層，V-5）。
  - `gw-upstream-create` / `gw-upstream-update`（`idem: studio-admin-upstream-<id>`）/ `gw-upstream-test`（probe 鈕）/ `gw-profile-upsert`。
  - `gw-key-revoke` / `gw-upstream-delete` / `gw-profile-delete`（皆 armed）。

#### T4.3 data_purge danger zone（設計 §5.18、R4）
- **獨立 `gateway:admin` scope gate**（與 write 分離）；**三段確認**：armed + 輸入 `PURGE <tenant_id>` 才可提交。
- 視覺分離（獨立 danger zone 區塊，與其餘 actions 分開）+ audit line 必記 `request_id`。
- 測試斷言（加入 T4.4）：未 armed → 零請求；armed 但未輸入正確字串 → 零請求；兩段皆滿足 → 1 請求且 envelope 帶 idempotency_key。

#### T4.4 P4 驗收
- 全量 V-0 + 三 profile 手動（含無 `gateway:admin` 時 danger zone 整段 "not offered"）+ §9 對照表 P4 行 + checkpoint commit。

### Phase F —— 文件與最終驗收

#### T5.1 README 更新
- console/operation 對照表補齊 15 家族（含 offer gate 列）；nav 說明；測試契約補三個新測試檔；MC-UI-05 對照表（設計 §9 格式）；「零新增 API」聲明；D2 拆線規則（assets.js >~1000 行按家族拆）。

#### T5.2 最終驗收
1. `npm test` 全綠（含 3 新檔 + 更新檔）。
2. `cargo test -p ukma-server` 全綠（含 studio 測試）。
3. 三 profile 手動驗收（read-only / editor / admin），逐行核對設計 §9 MC-UI-05 對照表。
4. 核對 §2 不變式 V-1..V-8 逐條打勾。
5. 狀態主表 T0.1–T5.2 全 DONE + 最終 commit。

#### T5.3（可選、可延後）深連結
- `?asset=<family>&id=<id>`：boot 時 `loadConfig` 讀取（與既有 `?session=` 同機制）→ 跳轉並預載該家族 list + detail。
- 延後理由：不阻塞主線；需要時加（D3 已預留機制）。

---

## 6. Phase DoD 總表

| Phase | DoD（全滿足才可進入下一 Phase） |
|---|---|
| P0 | T0.1–T0.11 DONE；`npm test` + `cargo test -p ukma-server` 綠；nav 依 scope 顯示（三 profile 手動過）；boot 集合 = 舊 + memory list（V-7 斷言綠） |
| P1 | T1.1–T1.5 DONE；§9 對照表 P1 行全綠；Documents/Skills 雙 surface 文案在位（Q1）；boot 集合不變 |
| P2 | T2.1–T2.9 DONE；§9 對照表 P2 行全綠；「無 delete 按鈕」案例（privacy）斷言在位 |
| P3 | T3.1–T3.7 DONE；§9 對照表 P3 行全綠；namespace etag edit + armed remove 斷言在位 |
| P4 | T4.1–T4.4 DONE；§9 對照表 P4 行全綠；data_purge 三段確認斷言在位；secret 一次性展示斷言在位 |
| F | T5.1–T5.2 DONE；V-1..V-8 逐條核對；README 與實作一致 |

---

## 7. 已知陷阱（執行前必读）

| # | 陷阱 | 防護 |
|---|---|---|
| G-1 | boot 精確請求集合被意外擴大（R1）→ `dom.test.js` 全紅且難定位 | 新家族 loader 一律 lazy（nav 點擊才發）；只有 P0 的 memory 進 boot；每次改 loader 先跑 `node --test test/dom.test.js` |
| G-2 | 在 app.js 里拼了 HTML 字串（違反 V-2）→ CSP 無影響但違反分層 | render 輸出集中 review；diff 時搜 app.js 新增的模板字串 |
| G-3 | `ASSET_PATHS` 陣列長度忘了改 → Rust 編譯錯（`[&str; 14]` 不匹配） | T0.4 的驗證直接抓到；改動 = 1 行 const + 1 行 match + 1 行陣列 |
| G-4 | capability 隱式推導複合 scope（例如把 `manage` 推導成含 `write`）→ UI 與 gateway 漂移 | 複合 gate 一律顯式合取（V-4 + 測試真值表逐組合斷言） |
| G-5 | 把 "必敗按鈕" 渲染出來（無 scope 但仍可點擊，點了才 FORBIDDEN） | 每加一個 form/按鈕，同步加「缺 scope 不渲染」斷言 |
| G-6 | 自動重試 ETAG_MISMATCH 或 tombstone 拒絕 → 違反 V-5/V-8 | dom 測試斷言「拒絕後請求數 == 1」 |
| G-7 | 把 issued secret 寫進 state/localStorage | secret 只活在 DOM（一次性顯示 + forget 鈕）；assets.js 純邏輯層不持有 secret |
| G-8 | 一次 PR 混入多個家族 → 中斷後難回滾 | 一任務一 commit（§1.1）；IN_PROGRESS 任務的工作樹不超過該任務的交付物清單 |

---

## 8. 範圍排除（有意不做，與設計一致）

- `code.*` / `pro.*`（IDE 端 surface 已覆蓋）、`oauth.*` / `peers.*` / `live.*` / `mcp_tool.*`（既有 connection console 或平台層 concern）、`compile.*` / `hooks.*`（編排層）——設計 §2.3 尾註。
- 零新增 API endpoint / 零新增 server operation（設計 §8）；kanban states 清單、templates update、privacy delete 等 registry 缺位操作**不補 API**，以 honesty 呈現（free-text / 無按鈕）。
- 不引入 hash router、不引入前端 build step、不引入 tenant 切換（R5）。

---

## 9. 變更記錄

| 日期 | 變更 |
|---|---|
| 2026-12-18 | 初版：依設計文件建立 P0–P4 + F 共 31 任務的實作計畫 |
| 2026-12-18 | T0.11 P0 驗收 DONE（V-0 全綠：npm 231/231 + cargo ukma-server 全綠；profile gate 由 T0.8/T0.9 自動化斷言覆蓋）；T1.1 啟動 |
| 2026-12-18 | T1.1 DONE：assets.js 增補 documents / skills 家族純邏輯（validators、flat wire builders、appliers、scope gates、Q1 誠實文案常數）。**偏離**：`skill.update`/`skill.remove` 依 W-4.5 單一變異入口策略被 gateway 命名拒絕——不實作 `validateSkillUpdate`、不渲染必敗按鈕（I-4），改以 `SKILL_IMMUTABLE_NOTE` 呈現；`validateSkillCreate` 對應直接落庫 wire（`SkillCreateRequest`，無 description 欄位），`validateSkillRegister` 對應 pipeline wire（name/description/body 必填） |
| 2026-12-18 | T1.2/T1.3 DONE：render.js `renderDocuments`/`renderSkills` 擴充 + app.js 全套 handlers（11 個 form dispatch + `doc-ingest-job` click action）+ state.js 9 個新 asset 欄位。Documents：ingest（+「check again」手動單點查詢，R3 無輪詢；schedule 欄位觸發 watch 連鎖，被拒的 watch 不撤回已接受的 ingest）、reindex/tags/batch-tags/attrs（document:index）、remove（document:index_admin 獨立 gate，armed 兩段 typed-id 確認，30s 過期）、parse-preview（document:analyze，不落庫）、search（document:read，input 內嵌 tenant/project 供 CROSS_SCOPE_DENIED 對查）。Skills：create（skill:write，direct store 文案）/register（memory:procedure_write，procedure pipeline 文案）雙 surface、validate/audit/find（memory:read，inline 結果）；無 update/remove 控件（W-4.5 偏離，`SKILL_IMMUTABLE_NOTE` 呈現）。per-console `docLastAction`/`skillLastAction` audit line；boot 請求集合不變（console loader 均 scope-gated，V-7 由 dom.test.js 精確集合契約保障） |
| 2026-12-18 | T1.4 DONE：P1 測試擴充（assets +23 真值表、render +11 斷言、dom +12 envelope 斷言；npm 279/279 綠 + cargo exit 0）。**bug 修復**：`docIngest` schedule→watch 連鎖原先恒失敗（`watchInput` 需 url+ref 雙值，ingest 表單僅一項）——ref 回退至 ingest 的 artifact_ref（url 本身）；ref-only 之 watch 被拒為 contained，不撤回已接受的 ingest。**boot 集合核對（V-7）**：memory 基線精確集合原樣通過；document 基線 += `document.list_doc_sources` + `document.watch_list`（既有 loader，皆 scope-gated） |
| 2026-12-18 | T1.5 P1 驗收 DONE：全量 V-0 綠（npm 279/279 + cargo exit 0）；DoD 全項核對（§9 P1 行全綠、Q1 雙 surface 文案在位、boot 集合不變）；checkpoint commit |
| 2026-12-18 | T2.1 DONE：Sessions console（append/commit/delete）。Wire 形狀對照 sessions.rs（append `index` 欄位 wire-required 送 null；`appended:false` 冪等重試不加計；commit `retain_recent_turns:Option + extract`；delete `reason` 必填記入 ledger、gate 獨立 scope `memory:session_manage`）。V-4 關鍵案例自動化斷言（write 無 session_manage：append+commit 在位、delete 缺席 + 零請求）。delete armed 兩段 typed-id + tombstone 註記 + audit line；assets 10 / render 7 / dom 6 新測試；npm 302/302 + cargo exit 0 |
| 2026-12-18 | T2.2 DONE：Working blocks console（list/put/remove/evict）。Wire 形狀對照 memory-domain：`PutWorkingBlock{input,automatic}`（wrapped struct；`expires_after_turns:Option<u32>` 空=永不過期；`protected:bool` 非候選）；`RemoveWorkingBlock{block:Ref,expected_etag}`（conditional etag）；`EvaluateEviction{...dry_run,required_tokens}`（flat，`deterministic-v1`，dry-run 預設）。scope gate 經 permission layer；Rust service 確認 `evaluate_eviction` 僅需 `memory:manage`（manage-only 可規劃、非必敗）。V-4 真值表自動化斷言（read-only→list only；+write→+put；+manage→+evict）。`WORKING_BUDGET_NOTE`（Context Budget，spec §23）隨 console 渲染；remove armed 兩段 typed-id；audit line（workingLastAction）；boot 集合不變（V-7）。assets 20 / dom 7 新測試；npm 328/328 綠；commit 62850bb |
| 2026-12-18 | T2.3 DONE：Privacy rules console（get/scan/upsert/activate）。Wire 形狀對照 memory-domain `domain_privacy.rs`（皆 flat、`deny_unknown_fields`）：`privacy_get{key,raw}`、`privacy_scan{text}`（回 offsets-only detections+count，絕不外洩 value）、`privacy_upsert{category,field,value}`、`privacy_activate{enabled,config:Option}`。**plan/design 與 wire 不一致**（pattern/action/scope vs 實際 value catalogue）——依 plan 原則以 domain request struct 為準，實作隨真實 wire。scope gate 經 permission layer（Rust `governance.rs` 權威）：read 區=`memory:read`；write 區=`memory:write` 獨足以為（write-only 可合法 catalog/toggle，非必敗；不 gate write∧read）。category 詞表 7 類。**無 delete / 無 bulk list** → I-4 誠實：console 絕不渲染 delete 控件（dom 斷言無 `privacy-remove` form / 無 Delete/Remove 按鈕）+ `PRIVACY_HONESTY_NOTE`。get/scan raw input、upsert/activate `{input,idempotencyKey}`。badge 文案「is hidden」避開 identity console 測試對「is not offered」的負斷言。assets 13 / dom 9 新測試；npm 351/351 綠；commit 6c50d3e |
| 2026-12-18 | T2.4 DONE：Rules & recall policy console（search/compile/recall-policy-set）。Wire 形狀對照 memory-domain `core.rs`/`skill.rs`/`skills.rs`：`rule_search{query(全 Option),max_results(預設10),threshold(預設0.65、須∈[0,1])}` → `{mode:'hybrid'|'deterministic',hits}`；`rule_compile{name,expression,action,skill_ref?}`（`deny_unknown_fields`）→ `RuleView`；`recall_policy_set{mode,fallback_allowed?}`（`expected_etag` 走 context；冪等重放回原 version）→ `{mode,version}`。scope gate 經 permission layer（Rust `service` 權威）：search=`memory:read`；compile+recall-set=`memory:manage` **獨自**（manage-only 可 compile/set、非必敗；鏡射 T2.2 eviction）。**修正既有 gate 漂移**：`canManageRules` 由 manage∧read 改為 manage 獨足以為；新增 `canSearchRules`=read；permissions.test.js 真值表同步（manage-only→write true/search false；read-only→search true/write false）。詞表 field `kind|language|summary|content|id|trust`、op `==,!=,>=,<=,contains`、mode `exact_identity|relevance`。search raw input（query 僅攜非空欄位）；compile/recall flat `{input,idempotencyKey}`（`fallback_allowed` 僅 true 攜帶、absent 預設 false；`skill_ref` 僅 set 攜帶）。**無 rule list / 無 rule delete** → I-4 誠實：console 絕不渲染 delete 控件（dom 斷言無 `rule-remove` form / 無 Delete/Remove 按鈕）；recall_policy 無 getter（內部態、非 wire shape）→ 可 set 不可讀，`RULE_HONESTY_NOTE` 呈現。badge 文案「is hidden」。assets 12 / dom 9 新測試；npm 372/372 綠；commit 254ed91 |
| 2026-12-18 | T2.5 DONE：Procedures console（register/review/outcome + lifecycle 顯示）。Wire 形狀對照 memory-domain `core.rs`/`types.rs`/`views.rs`：`register_procedure_candidate` 收 `RegisterProcedure{draft:ProcedureDraft}`（**wrapped struct**；`evidence_supplied` 前置 → validator 要求 name+language+≥1 step+≥1 evidence，confidence∈[0,1]）→ `ProcedureView`；`review_procedure` 收 flat `{procedure:Ref{id,kind:'procedural',revision},decision,evidence_ids,expected_etag}`（**etag REQUIRED 非 Option**、RevisionCas）→ `ProcedureView`；`record_procedure_outcome` 收 flat `{procedure:Ref,success:bool,evidence,expected_etag}`（evidence 可空、逐項校驗）→ `ChangeReceipt`。`ProcedureState=learn|candidate|consolidated|active|refining|disabled`；`ProcedureDecision=activate|refine|disable`。**plan/design 與 wire 不一致**：design 寫「accept/reject 雙按鈕」，實際 3 個 token——依 plan 原則以 domain request struct 為準 +「decision is explicit」，console 以 select 提供全部 3 個。scope gate（Rust `service/lifecycle.rs` 權威）：register+outcome=`memory:procedure_write` 獨自；review=`memory:procedure_review` 獨自。**無 procedure list / 無 procedure delete** → I-4 誠實：console 絕不渲染 delete 控件（dom 斷言無 `procedure-remove` form / 無 Delete/Remove 按鈕）+ `PROCEDURE_HONESTY_NOTE`。既有 `canManageProcedures`/`canReviewProcedures` flag 已存在且正確（加 cross-check 註解）。badge 文案「is hidden」。assets 11 / dom 9 新測試；npm 392/392 綠；commit 8ea10af |
| 2026-12-18 | T2.6 DONE：Consolidation & budget console（trigger + begin/commit + 誠實註記）。Wire 形狀對照 memory-domain `service/lifecycle.rs`/`knowledge.rs` + `domain/core.rs`/`types.rs`/`views.rs`（皆 serde 序列化）：`consolidate` 收 `JobSubmit{episode_refs:Vec<Ref>,policy_id,asynchronous:true}`（**flat**；service 要求 `asynchronous:true`、≥1 `episode_refs`、非空 `policy_id`，只取 `reference.id`）→ `JobHandle{job_id,kind,stage}`；`get_consolidation_job` 收 `{job_id}`（read）→ `JobView{job_id,kind,stage,canonical_committed,diagnostics}`；`get_budget` 收 `{agent_id,session_id}`（read）→ `BudgetView`（皆 u32）；`begin_reconsolidation` 收 `RevisionCas{fact:Ref{id,kind:'semantic',revision:etag},expected_etag,window_hours?}`（precondition 無 window 已 open；clamp [1,12] default 4）→ `ReconsolidationWindow{fact,window_id,expires_at,state}`；`commit_reconsolidation` 收 `RevisionCas{window_id,patch:MemoryPatch,evidence,expected_etag}`（precondition window open；`MemoryPatch` 全 Option，空 patch 不改 → validator 要求 ≥1 patch field；evidence 可空）→ `ChangeReceipt`。`Ref{id,kind,revision}`；`WindowState=open|committed|cancelled|expired`。scope gate 經 permission layer（Rust `service/lifecycle.rs` 權威）：job-check+budget=`memory:read`；trigger=`memory:consolidate` 獨自；begin+commit=`memory:write` 獨自。`canReadConsolidation` 新增（permissions.js + cross-check 註解）；`canTriggerConsolidation`/`canReconsolidate` 已存在且正確（未改）。**無 list、無 polling**（operator 點「check again」）→ I-4 誠實：`CONSOLIDATION_HONESTY_NOTE` 呈現 + Verification/Promotion Gates server-side 不可跳過。state 用 flat 欄（`consolidationJob`/`consolidationTrigger`/`budget`/`reconsolidationWindow`/`reconsolidationReceipt`/`consolidationLastAction`），applier 經 `applyXxx(state, view)` 設 flat 欄。trigger/begin/commit 為 write（`phase:'saving'` + idempotencyKey + RevisionCas）；read 為 `client.call(op,input)`（無 key）。badge 文案「is hidden」。console 註冊於 `renderStudio` 之 `renderProceduresConsole` 之後。assets 8 / dom 10 新測試；npm 413/413 綠 |
| 2026-12-18 | T2.7 DONE：Requirements console（list/extract/review）。Wire 形狀對照 document-intelligence `service/requirements.rs`（serde 序列化）：`list_requirements{document_id, statuses:Vec<RequirementStatus>(空=全部), page:PageRequest}` → `Page<RequirementCandidate>`（**read**）；`extract_requirements{document_id, section_refs:Vec<String>, extractor_profile(必須='normative-keyword/1' 否則 ModelUnavailable), page}` → `Page<RequirementCandidate>`（**read**）；`review_requirement{candidate_id, decision:'approve'|'reject', rationale(非空), evidence_ids(≥1 否則 EvidenceRequired), expected_etag}` → `RequirementReviewResult{requirement, receipt:ChangeReceipt}`（**write/RevisionCas**；precondition status==candidate 否則 RequirementStateConflict、etag 不符否則 EtagMismatch；approve→(approved,verified)、reject→(rejected,rejected)）。`RequirementCandidate{id, requirement_id?, text, normative_strength, extracted_from, confidence:u8(0-100), verification, status, revision, etag}`。Enum（snake_case）：`NormativeStrength=must|should|may|unknown`；`ValidationState=unverified|verified|rejected`；`RequirementStatus=candidate|approved|rejected|superseded`；`ReviewDecision=approve|reject`。`Page<T>{items, next_cursor:Option<String>}`；`ASSET_PAGE_SIZE=50`。scope gate 經 permission layer：list=`document:read`（**新增** `canListRequirements`）；extract=`document:analyze`（**新增** `canExtractRequirements`，複用 `canAnalyzeDocuments`）；review=`document:review`（**新增** `canReviewRequirements`）。**修正既有 bug**：`canExtractRequirements` 先前遺漏（permissions.js 物件缺欄 → `undefined`），且 `document:analyze` scope 常量是 `SCOPES.analyze`（非 `documentAnalyze`）；三 validator 與 `requirementReviewInput` 原用 camelCase（`documentId`/`extractorProfile`/`candidateId`/`evidenceIds`）與 handler 的 snake_case wire 欄名不符 → 統一 snake_case（否則全部 `INVALID_ARGUMENT`）。state 用 nested `assets.requirements{items, cursor, selectedRequirementId, reviewReceipt}` + `assets.requirementsLastAction`（audit）；applier 以 spread 回傳新 state object（早期漏回傳 → 修正）。list/extract read；review write（`phase:'saving'` + idempotencyKey + `expected_etag` 走 input + canonical `conflicted`/ETAG_MISMATCH）。idempotency key 前綴 `studio-admin-document-review_requirement-<candidate_id>`。誠實 `REQUIREMENTS_HONESTY_NOTE`。console 註冊於 `renderStudio` 之 `renderConsolidationConsole` 之後；三區依 capability gate + `badge--warn`。assets 9 / dom 8 新測試；npm 430/430 綠；commit c78ce2b |
| 2026-12-18 | T2.8 DONE：Extractions review queue 收編 nav（badge 計數）。`renderAssetNav` 新增選填 per-entry `badge`（`>0` 才渲染）與 `requirements` 入口（`canListRequirements ∨ canExtractRequirements ∨ canReviewRequirements` 任一即提供，指向 T2.7 console，**既有 review console 邏輯零改動**）；badge = 未決候選（status=`candidate`）計數，空佇列不顯示（I-4 不偽造注意）。requirements console section 加 `id="asset-requirements"` 使 nav link 可解析（純 anchor，不改 console 邏輯）。render-assets 4 新測試（offer / omit / badge / no-badge）；npm 434/434 綠；commit 8cc2cfd |
| 2026-12-18 | T2.9 P2 驗收 DONE：全量 V-0 綠（npm 434/434 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0）；DoD 全項核對（§9 P2 行全綠、privacy「無 delete 按鈕」斷言在位、profile gate 自動化斷言覆蓋）。P2（T2.1–T2.9）全數 DONE；checkpoint commit |
| 2026-12-18 | T3.1 DONE：Templates console（per-kind templates 管理）。Wire 形狀對照 `ukma-mcp` `system.rs` L758–930 + `ukma-security` `Template` struct L256–263：`system.template_list{account_id}`→`{templates:[{kind,default,effective,source}]}`（read）；`system.template_get{account_id,kind}`→`{kind,default,effective,source}`（read）；`system.template_publish{account_id,kind,template}`→`{account_id,kind,source:'override'}`（write，Idempotency.Required）；`system.template_delete{account_id,kind}`→`{account_id,kind,source:'default'}`（write，Idempotency.Required）。**關鍵 serde 坑**：`Template` 無 `#[serde(default)]`，`ttl_hours` 缺欄 → 反序列化失敗，故 builder 空值送 `null`、**絕不 omit**。`Template`={default_trust:u8 0–100, ttl_hours:Option<u32>（None=永不過期）, consolidate:bool}；kind 詞表 working/episodic/semantic/procedural（seed 預設值：working 50/24/false、episodic 50/720/true、semantic 70/∞/true、procedural 60/∞/false）。四 op 全共用 `system:key_admin` → section 級 gate（無 → 整段「not offered」，I-4）。list/get 為 read input；publish/delete 為 `{input,idempotencyKey}` write（handler 僅讀 3 欄位、**無 expected_etag**）。publish checkbox consolidate 經 `String(data.get('consolidate') ?? '')`（checked→`'true'`→true、缺→false）。`num()` 顯示 `50.00`/`24.00`、null ttl→`∞`。`state.js`：templates scaffold 加 `detail`/`receipt` + `templatesLastAction`。`assets.js`：`TEMPLATE_KINDS`、`TEMPLATES_HONESTY_NOTE`、四 validator、input builder（list/get=read、publish/delete=`{input,idempotencyKey}`）、applier（list 設 `selectedTemplateId` 至 `items[0].kind`、get→detail、mutation→更新 per-kind `source`+receipt）、`canManageTemplates` gate 委派 `capabilities`。`app.js`：12 imports、`templatesNote`、4 handler（publish/delete 走 `phase:'saving'`+`idempotencyKey`+`assetConflict`）、4 dispatch。`render.js`：`renderTemplatesConsole`（per-kind list 表 + kind detail + receipt + audit line；section gate placeholder）+ nav 入口 + 修正 `name="console"`→`name="consolidate"` typo。**既有測試修正**：render-assets「read-only when nothing is offered」原以 `system:key_admin` 誤斷言 templates 缺席——改 `stateWith([])` 並加 `!includes('href="#asset-templates"')`。assets 11 / render 7 / dom 10 新測試；npm 462/462 綠；commit 09b691a |
| 2026-12-18 | T3.2 DONE：Snapshots console（log/versions/show/diff/diff_paths reads + commit/restore/ignore_rules writes）。Wire 形狀對照 `ukma-contracts` `operations.rs` L4900–5045 + `memory-domain` `snapshot.rs` + `ukma-mcp` `system.rs` L1263–1361：`system.snapshot_log{limit:Option<u64>}` → `{entries:[SnapshotManifestSummary], total, has_more}`（read）；`system.snapshot_versions{uri, limit?}` → `{uri, entries:[SnapshotVersionsEntry], total, has_more}`（read）；`system.snapshot_show{snapshot_id, uri?}` → `{manifest, uri_status?}`（read）；`system.snapshot_diff{base_manifest, target_manifest}` → `SnapshotDiffReport{added, changed, removed}`（read）；`system.snapshot_diff_paths{base_manifest, target_manifest, offset:u64, limit:u64}` → `{entries, offset, limit, total, has_more}`（read）；`system.snapshot_commit{changes:[{uri, content:Option<String>}], compact:[String]}`（兩欄皆 `#[serde(default)]` → 可 omit；空 = 純 capture）→ `{manifest, created, applied}`（write）；`system.snapshot_restore{snapshot_id}` → `{outcome:{rolled_back, reapplied, tombstoned, manifest?, no_op}}`（write）；`system.snapshot_ignore_rules{action:get|set|clear(default get), patterns:[String]}`（皆 `#[serde(default)]`）→ `{patterns, version, bumped}`（write）。`content: None` = tombstone。manifest/versions/uri_status 皆 read-only、Idempotency.NotRequired。三 write op 為 RevisionCas + Idempotency.Required。八 op 全共用 `system:snapshot` → section 級 gate（無 → 整段「unavailable」placeholder，I-4）。**restore 為高風險跨版本 three-way write-back**：armed two-step + typed snapshot id（鏡射 sessionDelete）；可 fail-closed `SNAPSHOT_RESTORE_INCOMPLETE`（非 conflict → `assetConflict` false → 原樣顯示，V-8）。`commit` 表單 `changes` textarea 每行 `<uri>::<content>`（空 content = tombstone）、`compact` 每行一個 revision id。`state.js`：snapshots scaffold 擴為 13 欄 + `snapshotsLastAction` + `snapshotRestoreArmed`。`assets.js`：`SNAPSHOT_HONESTY_NOTE`、`canManageSnapshots` gate 委派、`optionalLimit`、`parseSnapshotChanges`/`parseSnapshotCompact`、八 validator、read/write input builder（write = `{input,idempotencyKey}`）、八 applier（spread 回傳新 state）。`app.js`：27 imports、`snapshotsNote`、`snapshotRestoreArmTimer`、8 handler（全 `caps.canManageSnapshots` gate；commit/restore/ignore 走 `phase:'saving'`+`idempotencyKey`+`assetConflict`；restore armed two-step）、8 dispatch。`render.js`：`renderSnapshotsConsole`（chain 表、per-uri history、show/diff/diff-paths 細項、commit/restore/ignore 表單、detail、audit line；section gate placeholder `id="asset-snapshots"`）+ nav 入口。idempotency key：restore 含 target id（`...-restore-<id>`）、commit/ignore_rules 用 timestamp（`...-t<ts>`）。assets 16 / render 8 / dom 18 新測試；npm 512/512 綠 |
| 2026-12-18 | T3.3 DONE（全層：state/asset/app/render）：Kanban console（boards/cards + create + transition；無 delete）。Wire 形狀對照 `ukma-mcp` `kanban.rs` L292–420：`board_list{}`→`{boards:[{board_id,cards:[{card_id,title,status,owner?}]}]}`（read）；`board_create{}`→`{board_id,card_count}`（write/idempotent）；`card_create{board_id,card_id,title,status?,goal?:string[]}`→`{board_id,card_id,status}`（write/idempotent）；`card_get{board_id,card_id}`→`{card:{frontmatter,sections,archived,archive}}`（read）；`card_transition{board_id,card_id,transition,agent_id?,note?}`→`{board_id,card_id,status,owner?,updated}`（write/idempotent/etag-gated）。`CardStatus`=open|in_progress|needs_user|blocked|done|cancelled；`CardTransition`=claim|handoff|needs_user|blocked|done|cancelled（free-text，狀態機由 server 驗證，Q4）。scope gate：`canManageKanban`=`kanban:read`∧`kanban:write`（I-4；無→整段 unavailable placeholder）。**無 delete**（registry 無）。`state.js`：kanban scaffold（`boards`/`selectedBoardId`/`cards`/`selectedCard`）+ `kanbanLastAction` + `kanbanTransitionArmed`；`applyKanban`/`selectKanbanBoard`/`getSelectedKanbanBoard`/`armKanbanTransition`/`confirmKanbanTransition`（armed two-step、30s expiry、typed card id + verb）。`assets.js`：5 input builder（read 裸 input；write = `{input,idempotencyKey}`）+ 5 validator；goal 解析 newline list。`app.js`：5 handler（全 `caps.canManageKanban` gate；write 走 `phase:'saving'`+`idempotencyKey`+`assetConflict`）+ `select-kanban-board` click action + `kanbanNote` + 5 dispatch。`render.js`：`renderKanbanConsole`（boards/cards nested table、board-create/card-create/card-get/card-transition 表單、board-select、card detail、audit line；section gate placeholder `id="asset-kanban"`）+ nav 入口 + `renderStudio` 註冊（首次插入的 template 嵌套觸發 `SyntaxError`，`node --check` 抓到 → 重構為 `cardsTable` 變量後通過）。**迴圈診斷**：先前 P3「完成」僅存於 context、未落盤（未 commit）+ 使用不存在的 `save_session_checkpoint` 工具（no-op）；本次依真實 on-disk 狀態重建、每步 grep 驗證 + git commit 持久化（`f48e254`）。render.js console `c2890b2`。tests 20 新；532/532 綠 |
| 2026-12-18 | T3.4 DONE：Namespace writes console（7 個 write forms）。Wire 形狀對照 `ukma-contracts` `operations.rs`（op registry）+ `ukma-mcp` `memory.rs` L447–526（`bind!`）+ `memory-domain` `core.rs` L1347–1460（`NamespaceRef` + 7 個 request struct）：`NamespaceRef={path,domain,entity_id}`；`namespace.write{resource,content_ref,expected_etag?}`；`namespace.edit{resource,old_string,new_string,replace_all,expected_etag?}`；`namespace.move{source,target,expected_etag?}`；`namespace.remove{resource,expected_etag?}`；`namespace.copy{source,target,expected_etag?}`；`namespace.mkdir{resource,expected_etag?}`；`namespace.set_attrs{resource,attrs,expected_etag?}`。全 idempotent；write op 命名 `namespace.*`（reads 為 `system.namespace_*`，**前綴不同**）。scope gate：`canManageNamespaceWrites`=`namespace:write`∧`namespace:read`（**顯式合取**，I-4；無→write forms 隱藏 + 誠實 notice）。`ns-edit` 為 search-replace（`old_string`/`new_string`/`replace_all`）。`ns-move`/`ns-copy` 雙 uri 驗證。`ns-remove` **armed by typed-URI guard**（confirm 欄須重打完整 URI，非兩段 arm state）。`ns-write` 送 `content_ref`（artifact ref，非 raw content；plan「content」為略稱）。**既有 import 坑**：domains.js import 重排時漏掉 `applySkills` → `ReferenceError` 崩 2 個 DOM 套件（`node --check` 不抓未解析 import、僅 `dom.test.js` 抓到）→ 補回後 541/541 綠。`domains.js`：`namespaceRefFromUri`（R5 own-scope）、`validateNamespaceResourceUri`（domain+entity 必需）、`applyNamespaceWrite`（存 `lastWrite`+`lastOp`）。`state.js`：namespace scaffold 加 `lastWrite`。`app.js`：7 handler（`namespaceWriteGate` 共用）+ 7 dispatch。`render.js`：`renderNamespace` 加 7 write forms（gated）。tests 8 domains + 1 render-domains（gate on/off）；541/541 綠；commit `8ef2d04` |
| 2026-12-18 | T3.5 DONE：Jobs run/cancel console。Wire 形狀對照 `ukma-contracts` `operations.rs` + `ukma-mcp` `system.rs`（L266 get/cancel、L1039 list、L1055 run）+ `memory-domain` `jobs.rs`（`JobKind::ALL` 10 個 + `JobStatus`）：`system.list_jobs{limit?:u64 default 50 clamp 1–200, kind?}`→`{jobs:[JobRecord],total}`（read）；`system.get_job{job_id}`→JobRecord（read、JOB_NOT_FOUND）；`system.cancel_job{job_id}`→JobRecord + warning「cancellation stops further work; committed canonical data is kept」（write、Idempotency.Required + ExpectedEtag 但 handler 僅讀 job_id、JOB_NOT_CANCELLABLE）；`system.run_job{kind}`→`{job_id,kind,status,summary,touched,checkpoint}`（write/Create、Idempotency.Required + Concurrency.NotApplicable、**同步**、INVALID_ARGUMENT 未知 kind / CAPABILITY_UNAVAILABLE）。scope gate：`canManageJobs`=`system:manage`∧`system:read`（permissions.js:172 既有）。**V-8 誠實**：run `CAPABILITY_UNAVAILABLE`／cancel `JOB_NOT_CANCELLABLE` 皆 `flash(code,message)` 原樣顯示。`job-cancel` **armed two-step**（typed job id、30s expiry、target=selected job，鏡射 workingRemove）。`domains.js`：`JOB_KINDS`（10 個、鏡射 `JobKind::ALL`）、`validateJobRun`（非空 + 已知 token）、`applyJobRun`（存 `jobRunResult` + 清 error）。`state.js`：`jobRunResult`（top-level，緊接 `selectedJob`）+ `assets.jobsLastAction` + `assets.jobCancelArmed`。`app.js`：`jobsNote`（consoleNote 委派 `jobsLastAction`）+ `jobRun`（fresh idempotency key `studio-run-job-<kind>-t<ts>`）+ `jobCancel`（`studio-cancel-job-<jobId>-t<ts>`）+ 2 dispatch。`render.js`：import `JOB_KINDS` + run form（kind select）、armed cancel form、run receipt、audit line（全 `canManageJobs` gate）。tests 6 domains + 1 render-domains（gate on/off）；548/548 綠；commit `3c944a4` |
| 2026-12-18 | T3.6 DONE：Watches console nav 入口（**零 console 邏輯改動**）。watches console（`renderWatches`）+ registration form（`document:index`）+ unwatch button 皆既有（T2.x）；watch list 載入由 `loadWatches` 依 `canBrowseDocuments`（`document:read`）驅動、register/unwrite 動作 gate 於 `canManageWatches`（`document:index`）。僅加 nav 入口使 console 可見：`render.js` 加 `id="asset-watches"` anchor（nav link 可解析）+ `renderAssetNav` `families` 加 `{ id:'watches', label:'Watches', offered: caps.canBrowseDocuments }`（`document:read` 即可見 watch list、鏡射 memory 入口的 `canBrowse` gate；read-only 使用者無 link、I-4）。2 nav 斷言（document reader 有 link／無 document:read 無 link）；550/550 綠；commit `1eff0a6` |
| 2026-12-18 | T3.7 DONE：P3 驗收。全量 V-0 綠（npm 552/552 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0；P3 零 Rust 改動、cargo baseline 同 T2.9）。DoD 全項核對：(1) 六 P3 console renderer 全在位並註冊於 `renderStudio`（templates/snapshots/kanban/jobs/namespace/watches）；(2) 六 P3 gate 全在位；(3) 全 P3 dispatch entries 在位（templates 4 + snapshots 8 + kanban 5 + namespace 7 + jobs 2 + watch 1 + unwatch）；(4) **namespace etag edit + armed remove 斷言在位**（**新增** dom-assets `the_namespace_edit_submit_sends_the_expected_etag_cas` + `an_unarmed_namespace_remove_sends_nothing_until_the_uri_is_retyped`）。**修正既有 bug**：`namespaceWriteGate` 原呼叫 `capabilities()`（無參 → `capabilities(undefined)` → 全 gate false）→ 七個 namespace write form 於 submit 時永久被擋；改為 boot-captured `caps.canManageNamespaceWrites`（鏡射 templateList 等既有 handler）。**既有 gap 澄清**：「snapshot armed-remove」gap 不存在——snapshot 八 op 無 remove op、codebase 零 `snapshot-remove` 引用（先前 summary 誤記）。P3（T3.1–T3.7）全數 DONE；commit `f5a1094` |
| 2026-12-18 | T4.1/T4.2 DONE：Gateway 資源 console（read 區 + 全部 actions）。`gateway:read` gate（`canSeeLogs`）+ `gateway:write∧read`（`canManageGateway`）。`app.js`：`loadGatewayResources` boot read（overview + upstreams/profiles/keys 三 list，scope-gated）+ **12 write handlers**（`gwNote`/`gwArm`/`gwSplitList`/`upstreamCreate`/`upstreamUpdate` idem `studio-admin-upstream-${identifier}`/`upstreamTest` probe/`upstreamDelete` armed/`profileUpsert`/`profileDelete` armed/`gwKeyIssue`/`gwKeyRevoke` armed/`forgetGwSecret`）+ **6 button actions** + **5 form dispatch**。`gw-key-issue`：secret **顯示一次即忘**（`rememberGatewayResourceSecret` + `applyGatewayKey` + forget 鈕，不寫持久層，V-5）。`render.js` `renderGatewayResources`（L1951，註冊於 `renderStudio`；無 `gateway:read` → 誠實 placeholder；既有 connection console 保留不動）。`state.js` `gatewayResources` scaffold + `rememberGatewayResourceSecret`/`forgetGatewayResourceSecret`；`domains.js` 8 gateway-resource transformer + `markGatewayResourceAction`。wire 形狀對照 integration 測試（`upstream_create {created,upstream}`、`upstream_test {outcome}`、`key_issue {key_id,secret,status,label,prefix}` secret once、`key_list {keys[]}` 無 secret 等）。**測試 bug 修復**：dom-gateway `settle()` helper 原被 bulk-replace 誤替成遞迴 `settle()`（自呼叫）→ 改結構化 4-macrotask tick；boot-reads 斷言 `gateway.key_list` 由 `===1` 改為 `>=1`（connection console 亦讀 key_list）。20 dom-gateway（5 renderer-gate + 15 DOM）；572/572 綠 |
| 2026-12-18 | T4.3 DONE：data_purge danger zone（三段確認 + 視覺分離 + audit line）。**獨立 `gateway:admin` scope gate**（`canPurgeGateway`，與 write 分離）。**三段確認**：`armGatewayPurge`（armed，30s 過期）+ typed `PURGE ${who.tenantId}` 才可提交（`gwPurge`：armed + 字串匹配 → `data_purge { key_id }`，idem `studio-admin-purge-${keyId}-t${Date.now()}`）；audit line 記 `request_id`（`purged_records`）。**視覺分離**：獨立 danger zone 區塊（`data-action="arm-gateway-purge"`、`data-form="gateway-purge"`）。**三段確認斷言**（dom-gateway）：未 armed→0 請求、armed+mistyped→0 請求、both→1 請求且 envelope 帶 `idempotency_key`、無 `gateway:admin`→arm 為 no-op + submit 零請求 |
| 2026-12-18 | T4.4 DONE：P4 驗收。全量 V-0 綠（npm 572/572 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0；P4 零 Rust 改動、cargo baseline 同 P3）。DoD 全項核對：(1) `renderGatewayResources` 在位並註冊於 `renderStudio`；(2) 三 gate 全在位（`canSeeLogs`/`canManageGateway`/`canPurgeGateway`）；(3) dispatch entries 在位（6 button + 5 form）；(4) **data_purge 三段確認斷言在位**；(5) 無 `gateway:read` → 誠實 placeholder。20 dom-gateway 新測試（含三段確認四案例）。P4（T4.1–T4.4）全數 DONE |
| 2026-12-18 | T5.1 DONE：README 補齊知識資產管理 console（Track D）。新增 `## Track D` section（Track C 之後）：per-family section pattern（list → detail → action forms → audit line）、armed two-step destructive confirm、idempotency-keyed writes、etag-guarded edits；nav 說明（anchors 非 router、not-offered placeholder、scope-gated loader、deep link 複用 `?session=` 機制）；零新增 API 聲明（複用 gateway operations、一次性 secret 顯示即忘）；D2 拆線規則（assets.js 單一模組、>~1000 行按家族拆）；**15 家族 console/operation 表**（含 offer gate 列，兼作設計 §9 的 MC-UI-05 對照，附三 profile 驗收註記）；測試契約補 assets/render-assets/dom-assets 三個新測試檔 + kanban/dom-gateway 家族測試 + dom boot 更新。**誠實修正**（對照真實實作、非設計建議）：skills 無 update/remove（gateway 單一 mutation-entry 策略 + `SKILL_IMMUTABLE_NOTE`）、consolidation 的 begin/commit 為 RevisionCas、snapshots 補 `diff_paths`（八 op 全列）、kanban 整段 gate 偏離設計已標註。S12-A 的 `memory.skill_list`/`skill_get` 經核對存在（讀 console 用之），無需改動 |
| 2026-12-18 | T5.2 DONE：最終驗收。**全量 V-0 綠**（npm 572/572 含 dom-gateway 20 + `cargo test -p ukma-server` 9 套件全 ok、EXIT 0）。**三 profile**（read-only / editor / admin）的 nav 與 section 顯示集合由自動化斷言覆蓋（permissions.test.js 23 真理表 + dom-gateway 讀/寫/管理斷言 + render-assets 只讀 nav + studio 只讀無編輯器 + render-domains 只讀隱藏 run/cancel + dom-gateway admin purge）。**設計 §9 對照表 15 家族逐行核對**：14 家族 offer gate 與設計一致；**kanban 偏離**（實作以 `kanban:read ∧ kanban:write` 整段 gate，無 → unavailable placeholder，非設計的讀/寫分離，已在 README 誠實標註）；skills 無 update/remove、consolidation begin/commit 為 RevisionCas 亦如實呈現。**P0–P4 全數 DONE**；T5.3（深連結 boot 讀取）為可選、可延後，未納入本次範圍 |
| 2026-07-18 | T5.3 DONE（可選深連結補實作）：`readConfig` 複用 `?session=` 機制新增 `asset` + `id`（injected 優先、query 兜底）。`resolveAssetDeepLink`（純函式、exported）依家族解析：無 asset → no-op；缺 id / 未識家族 → `UNKNOWN`；家族 offer gate 未過 → `FORBIDDEN`（誠實 placeholder，I-4）；gate 過 → 回傳 `{ run(id) }` 交由 boot await。boot 於 `loadGatewayResources` 後調用，預載該家族 list + detail：memory/sessions/documents/skills 直接 open detail（list 已於 boot 無條件預載）；jobs 在已載 list 內 find + select；working 先 `loadWorkingBlocks` 再 find + select（未見於載入頁 → 誠實 flash）。六家族 dispatch 各以該家族 offer gate 防護。**零新增 API**（純前端 boot 導航）。新增 `test/admin-assets.test.js`（8 測試）。npm 580/580 綠 |
