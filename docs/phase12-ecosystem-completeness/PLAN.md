# Phase 12 實作計畫——生態完備化（OpenViking 剩餘 9 缺口閉合：gateway · snapshot · reindex · metadata · FS/skills/rules/admin 補完 · Python SDK）

> 機器可讀版：`plan.yaml`（唯一追蹤來源；本檔為 human-readable）
> 輸入：`GAP_ANALYSIS.md`（2026-12-05，基線 = Phase 11 收口）
> 狀態詞彙：`proposed | ready | in_progress | implemented | verified | done | blocked`；
> `deferred` = 外部依賴
> 一個切片 `done` 僅當其 gate 命令通過 **且** ledger 條目＋evidence 目錄存在
> （INV-10：claim 由證據推導，不宣告）

## 1. 目標

閉合 9 個缺口領域（P0×1、P1×3、P2×5），並確保 `GAP_ANALYSIS.md` §3 的設計
邊界與 §4 的 non-goals 不被打破：

1. domain 保持 model-free（ADR-065）——LLM 只經 composition 層 adapter 到達
   （ADR-090）；
2. 缺失後端／引擎／授權 ⇒ fail closed（`UNAVAILABLE_ADAPTER` /
   `CAPABILITY_UNAVAILABLE` / `MODEL_UNAVAILABLE` / `GATEWAY_UNAVAILABLE` /
   `UPSTREAM_UNREACHABLE`），永不靜默 degrade 或假 provider（INV-06）；
3. 租戶／項目隔離、單一 writer owner（fencing）、etag CAS、冪等鍵、outbox
   語義、錯誤碼封閉集（INV-07）；
4. 不新增第三方 dependency；新增 crate 限 in-workspace 且零第三方 dependency
   （SBOM Ed25519 簽章組成不變；新 adapter 重用 workspace 內現有 crate，
   如 `ureq`）。

## 2. 基線（S12-S00 固定）

- 183 操作 / 33 scope / 40 錯誤碼 / 48 事件（spec 1.5.0，SCHEMA_CLOSED；
  `operation-registry.yaml` `counts` 塊；ADR-089 adjudicated）
- ~178 suites / ~1,900 tests / 0 failed；`ukma-contract-check` 13,700 / 0 failed
  （full gate 另含 SBOM 簽章過期 2 項，非功能缺陷）
- 38 workspace crates（desktop 為獨立 workspace，INV-15）
- 未閉合外部項：M9-S16-T8（發布版語料授權，deferred）；S11-S01 canonical
  schema/fixture/README llm block（partial，backfilled 2026-12-10）
- README §status 表數字部分過期（9404 / 37 / 24 / 36 為 Phase 9 數）——
  S12-S00 重驗基線並更新 README 為本 phase 權威數

## 3. Non-goals（明確不做；見 GAP_ANALYSIS.md §4）

managed/SaaS gateway（ADR-088）、代理 streaming（v1 非 streaming）、跨租戶
gateway 路由／多租戶 key 池、snapshot 壓縮／delta 編碼／自動淘汰、
GPU/cuVS、SAST/DAST、build/test 執行、ONNX runtime、新增第三方 dependency。

## 4. Workstreams（相互獨立，可並行）

| WS | 主題 | 切片 |
|---|---|---|
| WS-0 | 基線／治理 | S12-S00 |
| WS-A | gateway（LLM 代理） | S12-S01、S12-S02、S12-S03、S12-S04 |
| WS-B | 全域 snapshot | S12-S05、S12-S06、S12-S07 |
| WS-C | reindex | S12-S08 |
| WS-D | 內容 metadata | S12-S09 |
| WS-E | FS 補完 | S12-S10 |
| WS-F | skills 補完 | S12-S11 |
| WS-G | rules 補完 | S12-S12 |
| WS-H | admin 補完 | S12-S13、S12-S14 |
| WS-I | Python SDK | S12-S15 |
| WS-J | 表面收束 | S12-S16、S12-S17 |

## 5. ADRs（新；編號自 ADR-100；本 phase 開始前須全部 adjudicated，於 S12-S00）

| ADR | 標題 | blocks |
|---|---|---|
| ADR-100 | Phase 12 registry expansion governance（估算 231 ops / 37 scopes / 45 errors / 60 events；最終數由 S12-S17 adjudicate） | S12-S17 |
| ADR-101 | Gateway upstream 註冊表（store 持久化；API key at-rest 加密（重用 M9-S08 key）；憑證永不入 log；加密 key 缺失 ⇒ fail closed） | S12-S01 |
| ADR-102 | Gateway context-profile 政策（capability→upstream 選擇＋fallback 鏈序＋token budget 硬上限＋timeout；`BUDGET_EXCEEDED` 硬拒，不自動升級） | S12-S02 |
| ADR-103 | Gateway keys＋capture（per-key capture 開關；capture 記錄經 M9-S08 privacy 遮蔽管道；`capture/reset`＝重新開始保存） | S12-S03 |
| ADR-104 | Gateway 代理數據面（獨立 listener port；OpenAI-compatible 非 streaming v1；`GATEWAY_UNAVAILABLE`／`UPSTREAM_UNREACHABLE` fail closed 指名缺失；streaming deferred 誠實標記；S11-S01 model port 路徑不變，可選 config flag 經代理路由） | S12-S04 |
| ADR-105 | 全域 snapshot 儲存（manifest = 內容位址化不可變記錄，指向 revision 而非複製 payload；append-only；per-profile 落點 A/B/C；ignore = 路徑 glob 清單） | S12-S05..S07 |
| ADR-106 | Snapshot restore（三方 diff：changed→roll back、tombstoned→依台帳重應用、missing→tombstone；`SNAPSHOT_RESTORE_INCOMPLETE` fail closed 指名失敗 URI，永不靜默部分；依 (snapshot_id, 目標狀態) 冪等） | S12-S07 |
| ADR-107 | reindex 語意（依 stored source 重建 semantic/vector 索引；LLM 未接線 ⇒ static-embedding 路徑決定性、輸出 byte-identical；LLM 接線臂誠實披露非決定性；`SOURCE_UNAVAILABLE` fail closed；job 化） | S12-S08 |
| ADR-108 | 內容 metadata（tags ≤32/URI；batch 1–50 URIs 逐 URI 結果（部分成功不靜默）；attrs string→string、value ≤4 KiB（`RESOURCE_LIMIT`）；保留前綴 `ukma.*`；search 請求 schema 附加 `tags`/`attrs` 過濾（additive field）） | S12-S09 |
| ADR-109 | FS 補完（`namespace.copy` 深度複製子樹（內容＋索引＋revision）＋向量記錄經 VectorPort 同步（INV-12，失敗回滾）；`namespace.mkdir` 顯式目錄節點；namespace attrs 與 ADR-108 同設計） | S12-S10 |
| ADR-110 | skills 補完（`skill_validate` = 決定性 schema 校驗（frontmatter 必填欄位、size cap、name 格式；違反清單結構化回傳，非錯誤碼）；`skill_find` = hybrid（LLM 接線→semantic；離線→lexical，誠實標籤）；`skill_audit` = append-only 變更史（所有權＋版本）） | S12-S11 |
| ADR-111 | `rule_search` 語意（對 `rule_compile` 產出的可召回條件做決定性條件評估（＋模糊條件 hybrid 檢索當 LLM 接線）；回傳排序清單＋provenance（rule id、compiled version、matched conditions）；不需 LLM 即可用） | S12-S12 |
| ADR-112 | admin 補完（groups = named user 集＋**advisory** ACL 繼承（不削弱既有 `acl_grant/revoke` 語義）＋成員變更 audit trail；memory-templates = per memory-type 預設→override→restore 三態；user freeze = soft lock 狀態機 UNFROZEN→FROZEN（`USER_FROZEN` 拒新寫入、資料完整、unfreeze 恢復）） | S12-S13、S12-S14 |
| ADR-113 | Python SDK（stdlib-only（`urllib`）；自 registry codegen（與 Go SDK ADR-085 同模式）；pip 包 `ukma-sdk`（獨立分發，不入主 SBOM）；CI 無 Python ⇒ `sdk: skipped` 不宣稱 parity（ADR-099 模式）） | S12-S15 |

## 6. 切片（依 topological order）

### S12-S00 — 基線裁決＋registry 擴張骨架（WS-0，2pd，ADR-100..113，deps：無）

- **目標**：固定基線（183/33/40/48、contract-check 13,700/0），裁決 ADR-100..113，
  預留 op/scope/error/event 位，更新 README 過期數字。
- T1：固定 base commit＋registry 快照；完整 gate 跑一次作為基線證據
  （fmt / check / clippy / test / contract-check）。
- T2：draft ADR-100..113；裁決 op/scope/error/event delta（估算：＋48 ops——
  gateway 18、system snapshot 8、reindex 2、document metadata 3、namespace 4、
  memory skills 3、memory rule 1、system admin 9；＋4 scopes：
  `gateway:read`、`gateway:write`、`gateway:admin`、`system:snapshot`；
  ＋5 errors：`GATEWAY_UNAVAILABLE`、`UPSTREAM_UNREACHABLE`、
  `BUDGET_EXCEEDED`、`SNAPSHOT_RESTORE_INCOMPLETE`、`USER_FROZEN`；
  ＋12 events：`gateway.upstream.tested`、`gateway.capture.reset`、
  `gateway.key.issued`、`gateway.data.purged`、`system.snapshot.committed`、
  `system.snapshot.restored`、`document.index.rebuilt`、`document.tags.updated`、
  `document.attrs.updated`、`namespace.copied`、`namespace.dir.created`、
  `namespace.attrs.updated`）；裁定 gateway/snapshot 邏輯落點
  （in-workspace 新 crate 零第三方 dependency，或置於 `ukma-composition`；
  兩者 SBOM 等價）。
- T3：在 registry 註冊本 phase 的 error/scope/event 預留（reservations only，
  不實作）；更新 README §status 表（9404/37/24/36 → 13,700/40/33/48 基線數）。
- **Gate G-200**：完整回歸（fmt / check / clippy / test / contract-check）
  全綠且與基線一致。

### S12-S01 — Gateway：upstream CRUD＋test＋import-vlm（WS-A，8pd，ADR-101，deps：S12-S00）【P0】

- **設計**：`gateway` 新域（18 ops 之首 7 個）。upstream 註冊表：
  identifier、base_url、model aliases、capability tags；API key at-rest 加密
  （重用 M9-S08 加密 key；key 缺失 ⇒ fail closed 指名，INV-06）；憑證永不入
  log（log 衛生測試）。`upstream_test`：對 base_url 發探測請求（可選 model
  探測），回傳 `ok | unreachable | auth_failed`＋延遲；`import_vlm`：把
  S11-S01 model port 的 env 配置（`UKMA_LLM_BASE_URL`/`API_KEY`/`MODEL`）
  導為一個 upstream（對應 OpenViking `import-vlm` embedded 語義）。
- T1：upstream 持久化（A 單檔 / B SQLite / C Postgres；加密存取層）。
- T2：7 個 op 實作＋wire schema（create/list/get/update/delete/test/import_vlm）。
- T3：authorization（`gateway:write`／`gateway:read` 默拒；跨租戶 ⇒ FORBIDDEN，
  INV-12）。
- T4：五類測試＋e2e（create→test（loopback fixture upstream）→list→update→
  delete；key 缺失 fail-closed arm；log 衛生 arm）。
- **Gate G-201**：`cargo test -p ukma-integration --test gateway_upstreams`。

### S12-S02 — Gateway：context-profile 政策＋overview（WS-A，6pd，ADR-102，deps：S12-S01）【P0】

- **設計**：context profile = named 政策：capability 標籤集合 → upstream
  選擇＋fallback 鏈序（ordered list）＋token budget（per-request 硬上限）＋
  timeout 秒數。`BUDGET_EXCEEDED` 硬拒（不自動升級、不靜默降級）。
  `gateway.overview`：caller 權限＋部署警告＋用量摘要（per-upstream 請求數／
  失敗數／延遲分位）——合併 OpenViking `access`＋`guides`＋`overview` 的
  唯讀語義為單操作。
- T1：profile 型別＋持久化＋validation（fallback 鏈無環；budget > 0）。
- T2：4 個 op 實作（upsert/list/get/delete）＋`overview`。
- T3：budget/timeout 政策執行器（供 S12-S04 數據面呼叫；單測：超限硬拒）。
- T4：五類測試＋e2e（upsert→list→get→delete 生命週期；無環驗證；
  無 profile ⇒ 代理面 fall back 至預設 upstream 或 `GATEWAY_UNAVAILABLE`
  指名）。
- **Gate G-202**：`cargo test -p ukma-integration --test gateway_profiles`。

### S12-S03 — Gateway：keys＋capture＋logs＋data purge（WS-A，8pd，ADR-103，deps：S12-S02）【P0】

- **設計**：gateway keys（與 `system.key_*` 平行、獨立命名空間）：issue（
  per-key 用途標籤＋capture 預設開關）／list／revoke；per-key capture
  （開關＝是否保存經該 key 的對話）；`capture_reset`＝重新開始保存（清空
  已存 capture 並重置計數，對應 OpenViking `capture/reset`）；capture 記錄
  經 M9-S08 privacy 遮蔽管道（敏感欄位 redact 後才入 log）；`logs`＝caller
  可見範圍內的請求日誌（key 級過濾、時間範圍、分頁）；`data_purge`＝admin：
  刪除指定 key 的 capture＋upstream 用量統計（irreversible，需 `gateway:admin`，
  audit-trailed）。
- T1：key 生命週期（issue/list/revoke；secret 僅 issue 時回傳一次；
  at-rest 加密同 ADR-101）。
- T2：capture 儲存＋reset；privacy 遮蔽接線（redaction 測試）。
- T3：`logs`（分頁＋過濾）＋`data_purge`（audit trail）。
- T4：五類測試＋e2e（issue→capture on→fixture 流量→logs 可查→reset→
  計數歸零→revoke；非 owner 不可 purge；遮蔽字段不入 log arm）。
- **Gate G-203**：`cargo test -p ukma-integration --test gateway_keys`。

### S12-S04 — Gateway：代理數據面（WS-A，10pd，ADR-104，deps：S12-S02）【P0】

- **設計**：獨立 listener port（`UKMA_GATEWAY_PORT`；與既有 HTTP surface
  平行，非第二協議——envelope 模式（INV-13 精神））。數據面路由：
  `/v1/chat/completions`（OpenAI-compatible 請求/回應 envelope）、
  `/v1/models`（聚合 upstream model aliases）。請求流：auth（gateway key）→
  依 capability 選 profile → upstream 選擇＋fallback 鏈 → budget/timeout
  執行 → 轉發（`ureq`，重用 S11-S01 adapter 基礎）→ 回應封裝＋log＋
  capture（若開）。失敗路徑：無 key／無 upstream ⇒ `GATEWAY_UNAVAILABLE`
  指名缺失；upstream 不可達 ⇒ fallback 或 `UPSTREAM_UNREACHABLE`；
  超限 ⇒ `BUDGET_EXCEEDED`。streaming：v1 不支援（`"stream"` 請求 ⇒
  結構化 400＋`streaming: not-supported-v1` 標籤，誠實標記）。
  S11-S01 model port 路徑**不變**；新增可選 config flag
  `UKMA_LLM_VIA_GATEWAY=1` 使 model port 經本地代理路由（opt-in，預設 off）。
- T1：listener 啟動（port 綁定；profile capability 回報 `gateway:
  running|stopped`）。
- T2：路由＋envelope 轉發（非 streaming；重試僅在 fallback 鏈內、
  冪等安全語義）。
- T3：failure arms（GATEWAY_UNAVAILABLE / UPSTREAM_UNREACHABLE /
  BUDGET_EXCEEDED 各一；log 衛生）。
- T4：e2e（loopback fixture upstream：chat 往返→logs/capture 可查→
  fallback 鏈切換→streaming 誠實 400→`UKMA_LLM_VIA_GATEWAY` arm）。
- **Gate G-204**：`cargo test -p ukma-integration --test gateway_proxy`。

### S12-S05 — Snapshot：commit／log／versions／show（WS-B，8pd，ADR-105，deps：S12-S00）【P1】

- **設計**：manifest = 內容位址化不可變記錄：`{id: sha256(manifest),
  created_at, parent_id, base: {entity_uri → revision_id 全集},
  deletion_ledger_state, ignore_rules_version}`。append-only 儲存
  （A 單檔 jsonl / B SQLite / C Postgres）。**指針而非 payload 複製**
  （與既有 per-entity revision 設計一致）。`versions` = per-URI revision
  歷史（delegate 至既有 document revision 機制，全域視圖）。`show` =
  manifest 檢視（全域摘要或單 URI 狀態）。
- T1：manifest 型別＋append-only 儲存（A/B/C）。
- T2：4 個 op 實作（commit/log/versions/show）＋ignore 讀取（ignore 規則
  型別定義於此；set/clear 於 S12-S06）。
- T3：commit 冪等（同一 revision 圖重 commit ⇒ 回傳既有 manifest id，
  no-op）。
- T4：五類測試＋e2e（commit→log 可見→show 對照當前狀態→versions 單 URI
  歷史；跨域 entity（namespace＋document＋memory）皆入 manifest；
  冪等 arm）。
- **Gate G-205**：`cargo test -p ukma-integration --test snapshot_commit`。

### S12-S06 — Snapshot：diff／diff-paths／ignore（WS-B，6pd，ADR-105，deps：S12-S05）【P1】

- **設計**：`diff` = 兩 manifest 三方對照（added / changed / removed，
  per URI＋revision id）；`diff-paths` = changed URI 分頁清單（OpenViking
  語義：page changed source files）；`ignore` = 路徑 glob 規則清單
  （get/set/clear 三 action 單操作），被 ignore 的 URI 不入 manifest
  （commit 時過濾；ignore 變更使後續 manifest 的 `ignore_rules_version`
  遞增）。
- T1：diff 演算（含 tombstone 語義：removed = 目標有、當前無）。
- T2：3 個 op 實作（diff/diff_paths/ignore）＋分頁。
- T3：ignore glob 語義（anchored；set 為全量取代；clear 清空）。
- T4：五類測試＋e2e（commit A→改一 entity→commit B→diff A..B 恰為該
  entity→diff-paths 分頁→ignore 設 glob→commit C 不含被 ignore URI）。
- **Gate G-206**：`cargo test -p ukma-integration --test snapshot_diff`。

### S12-S07 — Snapshot：restore（WS-B，10pd，ADR-106，deps：S12-S06）【P1】

- **設計**：restore(snapshot_id) = 三方 delta 應用：① changed URIs →
  roll back 至 manifest 釘扎 revision（經既有 revision 機制）；② 當前
  tombstoned 但 manifest 存在的 URIs → 依刪除台帳重應用（undo tombstone）；
  ③ manifest 無、當前存在的 URIs → tombstone（經台帳，可逆）。
  失敗路徑：任一 URI 不可用 ⇒ `SNAPSHOT_RESTORE_INCOMPLETE` 指名失敗 URI
  清單，已應用部分**回滾**（不靜默部分，INV-06 精神）。冪等：
  (snapshot_id, 目標狀態) 重放 = no-op（回傳既有狀態摘要）。restore 自身
  產生一個新 commit（parent = restore 前的 HEAD，標記 `restored_from`）。
- T1：三方 delta 演算（unit：added/changed/removed/tombstone 四類）。
- T2：restore 應用＋回滾臂（部分失敗→全回滾→再試成功）。
- T3：冪等重放＋`restored_from` 標記＋audit trail。
- T4：五類測試＋e2e（commit A→改 3 實體→commit B→restore A→狀態 == A →
  重放 no-op；tombstone 類：A 有、B 期間刪除的 URI 在 restore 後復活；
  失敗回滾 arm；`SNAPSHOT_RESTORE_INCOMPLETE` arm）。
- **Gate G-207**：`cargo test -p ukma-integration --test snapshot_restore`。

### S12-S08 — reindex（WS-C，6pd，ADR-107，deps：S12-S00）【P1】

- **設計**：`document.reindex`（單 URI 或 namespace scope；`mode:
  semantic | vector | full`）：讀 stored source（DocumentSourcePort，
  ADR-094）→ re-parse → re-embed（LLM 未接線 ⇒ static-embedding，
  **決定性 byte-identical**；LLM 接線臂誠實披露非決定性）→ 取代索引
  條目。`system.reindex` = 全店（durable job；walk 所有已索引 URI，
  逐一走 document reindex 管道；job 狀態可查可取消）。失敗：source
  不可用 ⇒ `SOURCE_UNAVAILABLE`（逐 URI 報告，job 部分完成不靜默）。
- T1：`document.reindex` 管道（re-read→re-parse→re-embed→swap）。
- T2：`system.reindex` job 化（lease/retry/checkpoint/resume，watch_refresh
  同模式）。
- T3：決定性 arm（LLM 未接線：連續兩次 reindex 輸出 byte-identical）。
- T4：五類測試＋e2e（ingest→改 source→reindex→search 反映新內容→
  決定性 diff 為空；source 404 fail-closed arm；job 取消 arm）。
- **Gate G-208**：`cargo test -p ukma-integration --test reindex`。

### S12-S09 — 內容 metadata：set_tags／batch／attrs＋search 過濾（WS-D，6pd，ADR-108，deps：S12-S00）【P2】

- **設計**：tags = per-URI string set（≤32；超過 ⇒ `RESOURCE_LIMIT`）；
  `batch_set_tags` = 1–50 URIs（逐 URI 結果：成功/失敗原因，部分成功
  不靜默）；attrs = string→string map（value ≤4 KiB ⇒ `RESOURCE_LIMIT`；
  保留前綴 `ukma.*` 為系統管理，user 寫入 `ukma.*` ⇒ `INVALID_SCHEMA`）。
  tags/attrs 附於 document entity revision（因此被 snapshot 天然 capture）。
  search 請求 schema 附加 `tags`/`attrs` 過濾欄位（additive；既有呼叫
  不受影響）。
- T1：tags/attrs 型別＋validation＋cap。
- T2：3 個 op 實作（set_tags/batch_set_tags/set_attrs）。
- T3：search 過濾欄位（AND 語義：tags 全部命中；attrs key=value 全部命中）。
- T4：五類測試＋e2e（set→search 過濾命中→batch 部分失敗報告→cap
  超限 arm→`ukma.*` 保留 arm→snapshot 含 tags arm（與 S12-S05 交叉，
  若 S12-S05 未 done 則此 arm 標 `pending-s05`）。
- **Gate G-209**：`cargo test -p ukma-integration --test content_metadata`。

### S12-S10 — FS 補完：copy／mkdir／attrs（WS-E，8pd，ADR-109，deps：S12-S00）【P2】

- **設計**：`namespace.copy` = 深度複製子樹（內容＋索引＋revision 鏈；
  目標取得新 revision 根）；向量記錄經 VectorPort 同步（INV-12；同步
  失敗 ⇒ 整體回滾，無 drift）；冪等（重 copy = 以新 revision 覆蓋目標）。
  `namespace.mkdir` = 顯式目錄節點（空目錄亦可 `stat`/`ls`）。
  `namespace.set_attrs`／`get_attrs` = 與 ADR-108 同設計（保留前綴
  `ukma.*`）。WebDAV 表面（ADR-083）同步擴路徑（MKCOL/PROPFIND 對應
  mkdir/attrs）。
- T1：copy 深度複製＋VectorPort 同步＋回滾臂。
- T2：mkdir 顯式節點＋4 個 op 實作（copy/mkdir/set_attrs/get_attrs）。
- T3：WebDAV 表面擴路徑＋envelope 客戶端 smoke。
- T4：五類測試＋e2e（write→copy→兩樹獨立（改 source 目標不變）→
  mkdir→stat 可見→attrs set/get→向量同步回滾 arm；own-tenant
  跨租戶 FORBIDDEN arm）。
- **Gate G-210**：`cargo test -p ukma-integration --test fs_completion`。

### S12-S11 — skills 補完：find／validate／audit（WS-F，6pd，ADR-110，deps：S12-S00）【P2】

- **設計**：`skill_validate` = 決定性 schema 校驗（frontmatter 必填：
  name/description；size cap；name 格式 `^[a-z0-9][a-z0-9-]*$`）；回傳
  結構化違反清單（200＋violations[]，非錯誤碼）；`skill_find` = 對
  skill 名＋description 的 hybrid 搜尋（LLM 接線 ⇒ semantic；離線 ⇒
  lexical；誠實標籤 `mode: semantic|lexical`）；結果為 L0 摘要
  （progressive disclosure 一致：find 給 L0，get 給全文）；
  `skill_audit` = append-only 變更史（register/update 的 who/when/version，
  所有權＝最後寫入者）。
- T1：validate schema＋違反清單型別。
- T2：find 索引（register 時建；hybrid 雙臂）。
- T3：audit 變更史（append-only；不可改寫）。
- T4：五類測試＋e2e（register→validate（合法/非法兩 fixture）→find（離線
  lexical 臂＋接線 semantic 臂）→audit 生命週期；跨 skill 不泄漏 arm）。
- **Gate G-211**：`cargo test -p ukma-integration --test skill_closure`。

### S12-S12 — rule_search（WS-G，4pd，ADR-111，deps：S12-S00）【P2】

- **設計**：`memory.rule_search`（task_context 入參）= 對
  `memory.rule_compile` 產出的可召回條件做**決定性**條件評估（structured
  條件：field/op/value 三目組合；全匹配才算 hit）；模糊條件（自然語言
  描述）當 LLM 接線時走 hybrid 檢索（誠實標籤）；回傳排序清單＋
  provenance（rule id、compiled version、matched conditions 清單）。
  不需 LLM 即可用（純決定性臂）。
- T1：條件評估器（三目組合；unit 全枚舉）。
- T2：`rule_search` op 實作＋provenance 型別。
- T3：hybrid 臂（LLM 接線；離線 fall back 至純決定性＋標籤）。
- T4：五類測試＋e2e（rule_compile→rule_search（命中/未命中/模糊三 fixture）
  →provenance 完整；離線臂 arm）。
- **Gate G-212**：`cargo test -p ukma-integration --test rule_search`。

### S12-S13 — admin 補完：groups（WS-H，6pd，ADR-112，deps：S12-S00）【P2】

- **設計**：groups = named user 集（own-account；`system.group_create/
  list/delete/members`（members 單操作三 action：list/add/remove））。
  ACL 繼承為 **advisory**：group grant 在 ACL 檢查時解析為成員的有效
  權限，但**不削弱**既有 `acl_grant/revoke` 的直接語義（direct 優於
  group；group 變更 audit-trailed；delete 含成員的 group ⇒ FORBIDDEN 指名）。
- T1：group 型別＋持久化＋members 生命週期。
- T2：4 個 op 實作＋ACL 檢查器 group 解析（direct 優先語義測試）。
- T3：audit trail（create/delete/add/remove 各一）。
- T4：五類測試＋e2e（create→add member→member 經 group 取得權限→
  直接 revoke 優於 group grant→remove member 權限消失→delete 空組成功／
  非空組 FORBIDDEN；跨 account FORBIDDEN arm）。
- **Gate G-213**：`cargo test -p ukma-integration --test admin_groups`。

### S12-S14 — admin 補完：memory-templates＋user freeze（WS-H，6pd，ADR-112，deps：S12-S13）【P2】

- **設計**：memory-templates = per memory-type 的配置三態（deployment
  **defaults** → account **override**（`publish`）→ `delete` 回退 defaults）；
  `template_list`（含 defaults＋effective 兩欄）／`template_get`／
  `template_publish`（全量取代）／`template_delete`（移除 override）。
  user freeze = soft lock 狀態機（UNFROZEN→FROZEN→UNFROZEN）：
  FROZEN ⇒ 該 user 的新寫入 op 被 `USER_FROZEN` 拒絕（讀取不受影響、
  資料完整）；unfreeze 恢復；freeze/unfreeze audit-trailed。
- T1：template 三態模型＋effective 解析。
- T2：5 個 op 實作（template_list/get/publish/delete＋user_freeze）。
- T3：freeze 狀態機＋寫入門（所有 write scope 檢查點掛接）＋audit。
- T4：五類測試＋e2e（defaults 讀→publish override→effective 變更→
  delete 回退；freeze→write 拒 `USER_FROZEN`→read 仍通→unfreeze→
  write 恢復；狀態機跳轉非法 arm）。
- **Gate G-214**：`cargo test -p ukma-integration --test admin_templates_freeze`。

### S12-S15 — Python SDK：codegen＋core＋pytest gate（WS-I，12pd，ADR-113，deps：S12-S01..S12-S14）【P1】

- **設計**：`sdk/python/`（獨立分發：pip 包 `ukma-sdk`；**stdlib-only**
  ——`urllib`/`json`/`http.server` 不用於 runtime，runtime 僅 `urllib`＋
  `json`）：自 registry codegen（與 Go SDK ADR-085 同模式：單一
  generator 輸出 Rust/MCP/TS/**Python** artifacts）：每 op 一個 typed
  request/response dataclass＋method；`UkmaClient`（sync，HTTP surface；
  envelope 語義同 bot/WebDAV：envelope client，非第二協議）＋
  session helpers。版本鎖定：`ukma_sdk.__spec__ = "1.6.0"`。
- T1：generator 擴 Python backend（模板＋codegen 腳本）。
- T2：core（`UkmaClient`：auth、envelope 編解碼、錯誤映射、重試
  僅冪等 op）。
- T3：pytest 套件（每 op 一個 round-trip 測試，經 loopback HTTP
  fixture server；231 op 全覆蓋；codegen 再生成 byte-identical 斷言）。
- T4：CI job（`sdk-python.yml`：有 Python ⇒ codegen＋pytest 全綠＋
  diff gate；無 ⇒ `sdk: skipped`，不宣稱 parity（ADR-099 模式））＋
  `sdk/python/README.md`（honest boundary）。
- **Gate G-215**：`sdk/python` codegen diff gate＋pytest 套件全綠
  （`python -m pytest sdk/python/tests -q`；無 Python 環境 ⇒
  `sdk: skipped` 標記）。

### S12-S16 — 全表面收束＋e2e＋benchmark 回歸（WS-J，8pd，deps：S12-S15）

- **設計**：48 個新 op 在**所有** surface 對齊：CLI（`ukma` 子命令）、
  HTTP（gateway admin 組）、MCP（tool 描述＋schema）、TS/Go codegen
  再生成 diff gate、WebDAV（FS 補完路徑）、desktop surface smoke。
  README §status 表更新（231 ops、新 scope/error/event 數、contract-check
  新數）；honest boundary 段補齊（gateway v1 非 streaming、snapshot
  非備份、reindex 決定性條件、freeze soft lock、Python SDK stdlib-only）。
  benchmark 回歸：`tools/memory-eval` 重跑（sample 臂；兩 run diff 空）。
- T1：CLI/HTTP/MCP 表面對齊（48 ops × 3 surface 矩陣）。
- T2：TS/Go codegen 再生成＋diff gate（byte-identical）。
- T3：README＋honest boundary 更新。
- T4：benchmark 回歸（`scripts/run_memory_eval.ps1`；report diff 空）。
- **Gate G-216**：`cargo test -p ukma-integration --test surface_parity_p12`
  ＋benchmark 報告 diff。

### S12-S17 — 合約閉合＋claim 推導（WS-ALL，4pd，ADR-100，deps：S12-S16）

- T1：registry 閉合（最終 op/scope/error/event 數由 S12-S17 adjudicate；
  估算 231/37/45/60；spec 1.6.0 SCHEMA_CLOSED）。
- T2：wire schema 重生＋TS/Go/Python codegen diff gate。
- T3：`coverage_matrix`＋`claim_level` gate。
- T4：`STATUS.md`＋`implementation-status.yaml` Phase 12 附錄＋完整 gate
  重跑（一次通過重驗所有 done claim）。
- **Gate G-217**：`cargo run -p ukma-contract-check && cargo run -p ukma-wire-schema -- --check`；
  **Gate G-218**：`cargo test -p ukma-integration --test claim_level`。

## 7. 缺口 → 切片映射

| 缺口（GAP_ANALYSIS.md §2） | 優先 | 切片 |
|---|:--:|---|
| R：Gateway LLM 代理 | P0 | S12-S01..S12-S04 |
| Y：全域 snapshot | P1 | S12-S05..S12-S07 |
| Z：reindex | P1 | S12-S08 |
| AA：內容 metadata（tags/attrs） | P2 | S12-S09 |
| A：viking:// FS 補完（cp/attrs/mkdir） | P2 | S12-S10 |
| D：skills 補完（find/validate/audit） | P2 | S12-S11 |
| E：rules 補完（search） | P2 | S12-S12 |
| N：admin 補完（groups/memory-templates/freeze） | P2 | S12-S13..S12-S14 |
| V：Python SDK | P1 | S12-S15 |

## 8. Resume 規則（中斷可續接）

1. **下一個切片** = 依 `deps` 拓撲序、其 deps 全部 `done` 的首個非-done
   切片；WS-A..WS-I 相互獨立可並行（唯 WS-I 須待 S01..S14 全 done）。
2. **done 驗證**：對任何 claim done 的切片，重跑其 gate 命令；gate 通過
   **且** ledger 條目與 evidence 目錄存在，done 才成立（INV-10）。
3. **ledger**：每次狀態變更先寫 `ledger/<slice>.yaml`（decision /
   changes / tests / license / timestamp / operator），再改 `plan.yaml`。
4. **blocked**：`blocked: await-<adr-id>`——blocking ADR `accepted` 前切片
   不得開始（本 phase 全部 ADR 於 S12-S00 裁決）。
5. **external**：本 phase 無外部授權依賴（M9-S16-T8 為 Phase 9 遺留，
   不阻塞本 phase；S12-S16 的 benchmark 回歸以 `corpus: sample` 前進）。
6. **冷啟動恢復**：讀 `plan.yaml`（狀態＋deps＋gates）→ `STATUS.md`
   （named deviations）→ 最近一筆 ledger 條目 → 重跑該切片 gate 確認 →
   依 §8.1 選下一切片。
7. **切片內中斷**：切片以 `in_progress` 記錄於 `plan.yaml`，`notes` 標
   最後完成的 task（T1..Tn）；恢復時自下一 task 續做，已完成 task 以
   其 unit test 重驗（不重做）。

## 9. 收口判準

- 18 切片全 `done`（S12-S00..S12-S17），每切片 gate 通過＋ledger＋
  evidence 齊備。
- 完整 gate 一次通過：fmt / check / clippy（`-D warnings`）/ 全量 test /
  `ukma-contract-check`（0 failed）/ wire schema `--check` /
  `coverage_matrix` / `claim_level`。
- 最終 registry 數由 S12-S17 adjudicate 並記於 `implementation-status.yaml`
  Phase 12 附錄（估算 231/37/45/60；spec 1.6.0 SCHEMA_CLOSED）。
- Python SDK：pytest 全綠＋codegen diff gate（或 `sdk: skipped` 誠實標記）。
- benchmark 回歸：`tools/memory-eval` 兩 run diff 空（`corpus: sample`）。

## 10. Honest boundaries（各 workstream 誠實邊界；收口時入 README）

- **gateway**：v1 非 streaming（`stream` 請求 ⇒ 結構化 400＋
  `streaming: not-supported-v1`）；self-hosted only（ADR-088 維持）；
  upstream API key at-rest 加密（M9-S08 key；缺失 ⇒ fail closed 指名）、
  憑證永不入 log；capture 記錄經 privacy 遮蔽管道；budget 硬上限
  （`BUDGET_EXCEEDED`，不自動升級）；S11-S01 model port 路徑不變
  （`UKMA_LLM_VIA_GATEWAY` 為 opt-in）。
- **snapshot**：manifest 指針（非 payload 複製）；append-only；restore
  非備份語義（操作 store 狀態；tombstone 經台帳重應用；不完整 restore
  全回滾＋`SNAPSHOT_RESTORE_INCOMPLETE` 指名）；無壓縮／delta 編碼／
  自動淘汰（non-goals）。
- **reindex**：決定性僅於 LLM 未接線（static-embedding；byte-identical）；
  LLM 接線臂誠實披露非決定性；source 不可用 ⇒ `SOURCE_UNAVAILABLE`
  fail closed；job 部分完成逐 URI 報告，不靜默。
- **metadata**：cap（tags ≤32/URI；batch 1–50；attr value ≤4 KiB）；
  `ukma.*` 保留前綴；tags/attrs 為 metadata（預設不被 privacy 遮蔽；
  文件化披露）。
- **FS 補完**：copy 深度複製＋向量同步失敗整體回滾（無 drift，INV-12）；
  mkdir 為顯式節點（隱式目錄語義不變）。
- **skills/rules**：validate 純決定性（不用 LLM）；find 離線臂 = lexical
  （誠實標籤）；rule_search 不需 LLM 即可用（純決定性臂）。
- **admin**：group ACL 繼承為 advisory（direct 優於 group；不削弱既有
  ACL 語義）；freeze 為 soft lock（拒新寫入、資料完整、unfreeze 恢復）。
- **Python SDK**：stdlib-only；codegen（非手工實作邏輯）；無 Python
  環境 ⇒ `sdk: skipped` 不宣稱 parity；無 managed/SaaS 宣稱。
