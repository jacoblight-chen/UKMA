# UKMA Phase 10 生態缺口閉合計畫（Gap Closure）

**機器可讀追蹤檔** [`plan-10.0`](./phase10-gap-closure/plan.yaml)
**授權規格** [`docs/UKMA_v1.2.3_Full_Spec.md`](./UKMA_v1.2.3_Full_Spec.md) §3 / §6 / §10 / §21 / §29 / §31
**基線** Phase 9 收尾（2026-12-03 最終 gate 重跑：contract-check 11923 / 0 failed；registry 160 操作（138 域＋22 system）/ 26 scopes / 43 errors / 44 events）
**規格版本** `1.4.0`（自 `1.3.0` additive-only；`api_major` 保持 `1`）
**建立日** 2026-12-03

> 本階段目標：閉合 Phase 9 盤點出的兩類缺口——**CodeGraph 招牌能力**（framework-aware routes、動態分派／跨語言橋接 synthesizer）與 **OpenViking 生態面**（可寫 namespace、MCP live context、bot＋evolution、WebDAV、遠端 watches、Go SDK、desktop、hosting），並**發布證據**（Profile C 三方等價複跑、LoCoMo 級評估，含 M9-S16-T8 裁決）。

---

## 0. 總則

### 0.1 治理

- 本計畫以 ADR + registry 為唯一事實來源：新行為 = 已 `accepted` ADR + `contracts/api/*` 註冊 + 生成物（wire schema、TS/Go SDK）diff 驗證；無 ADR 不註冊（INV-04）。
- 每個 slice 完成 = 五類測試（正／負／授權／版本／失敗路徑）＋ ledger 條目 ＋ gate 證據；`done` 只能由 gate 推導（INV-10）。
- 被阻擋的 slice 標 `blocked: await-adr`，不猜測規格。

### 0.2 不變式（Phase 9 的 INV-01..10 全部沿用，另增）

| ID | 規則 |
|---|---|
| INV-11 | 合成邊（route／bridge／callback／event）**永不升級為 `static_exact`**（CODE-001/002）；含合成邊時 completeness 必為 `partial` 或標記邊級別 |
| INV-12 | namespace 寫入僅限呼叫者自有 tenant；寫入目標限定 user-writable 域；向量態與內容態經 VectorPort 同步，不得漂移 |
| INV-13 | bot 與 WebDAV 是 envelope 客戶端（ADR-076 模式），不是第二協議；bot 不宣稱自主多步 agent 能力 |
| INV-14 | 公開評測語料**永不 vendor 入庫**；僅經授權＋SHA-256 釘扎的取得腳本放入本地快取 |
| INV-15 | desktop app 為獨立 workspace；主二進位 SBOM 組成分不變 |

### 0.3 角色

| 角色 | 職責 |
|---|---|
| Spec Owner | 審定新 ADR（ADR-078..088）與 registry 擴張（§6） |
| Slice Owner | 每個 `S10-Sxx` 切片；產出 ledger 與證據 |
| Gate Runner | 執行 gate 命令，證據存 `docs/phase10-gap-closure/evidence/<slice>/` |
| Reviewer | 審 ledger 的 `changes`／`tests`／`license` 欄 |

### 0.4 已知邊界（本階段起點）

| 邊界 | 說明 | 處理 |
|---|---|---|
| 語法偏差 | 8 語言 pinned 非 baseline（ADR-063） | 合成器僅建在已驗收語言上；新覆蓋語言走 golden fixture 量測（非對照上游行為） |
| LoCoMo 語料 | M9-S16-T8 deferred（授權未決） | S10-S13 先以授權門控實裝；授權前 CI 跑 sample fixture 並標 `corpus: sample` |
| Profile C 證據 | ADR-062 僅一次已檢入運行 | S10-S12 在 pinned artifacts 複跑，產出第二份獨立證據並 diff |
| JetBrains | REST client，無檔案型 MCP 配置 | S10-S07 決策點：若無檔案目標則保持 documented-skip（誠實邊界，不算完成目標） |

---

## 1. 基線（Phase 9 收尾，全部機器可驗證）

| 項目 | 值 | 驗證方式 |
|---|---|---|
| Workspace crates | 38 members（含 tools/、apps/） | `Cargo.toml` |
| 註冊操作 | 160（138 域＋22 system） | `contracts/api/operation-registry.yaml` |
| Scope / Error / Event | 26 / 43 / 44 | 三份 registry |
| Contract checks | 11923 / 0 failed | `cargo run -p ukma-contract-check` |
| 宣告層級 | `production_ready: true`（由證據推導） | `docs/implementation-status.yaml`、`claim_level` gate |
| 唯一開放項 | M9-S16-T8（公開語料入 CI，授權裁決） | `docs/memory-completeness/STATUS.md` |

---

## 2. 缺口清單（盤點依據：Phase 9 收尾 vs CodeGraph / OpenViking）

| # | 缺口 | 對照對象 | 本階段切片 |
|---|---|---|---|
| G1 | framework-aware routes（16+ web framework 的 route 節點＋`navigates` 邊緣） | CodeGraph | S10-S01 |
| G2 | 動態分派／跨語言橋接 synthesizer（callback、event emitter、iOS/RN/Expo、Tauri、React re-render、interface→impl） | CodeGraph | S10-S02 |
| G3 | 可寫 namespace 語意（`ukma://` 任意 user-writable URI 的 write/mv/rm＋向量同步） | OpenViking `viking://` | S10-S03 |
| G4 | MCP live context（外部 MCP server 註冊為 live context 節點、工具目錄語意搜尋、調用策略） | OpenViking | S10-S05 |
| G5 | agent 接線 12 → 18+（＋copilot-jetbrains、ibm-bob、factory-droid、qwen-code、dsh、grok-build、kimi-code、qoder、pi） | CodeGraph（20 targets） | S10-S07 |
| G6 | VikingBot 對應物：chat harness＋agent evolution 迴路 | OpenViking | S10-S06 |
| G7 | WebDAV 表面 | OpenViking | S10-S04 |
| G8 | 遠端資源 watches（排程 re-ingest＋revision 追蹤） | OpenViking | S10-S11 |
| G9 | Go SDK（registry codegen，與 TS codegen 同等 gate） | OpenViking（Python/Go/TS） | S10-S08 |
| G10 | desktop app（獨立 workspace、webview 殼） | OpenViking（desktop app） | S10-S09 |
| G11 | hosting 部署產物（Dockerfile＋compose＋runbook；自託管，不宣稱 SaaS 運營） | OpenViking | S10-S10 |
| G12 | Profile C 三方等價**複跑**（新證據＋CI job） | 自身誠實邊界 | S10-S12 |
| G13 | LoCoMo 級評估發布（授權門控語料＋可選 judge 臂＋公開報告；閉合 M9-S16-T8） | OpenViking（LoCoMo/tau2 公開結果） | S10-S13 |

---

## 3. 切片總表（14 切片，合計 ~131 人日）

| 切片 | WS | 標題 | 人日 | ADR | 依賴 | Gate |
|---|---|---|---|---|---|---|
| S10-S00 | WS-A | 基線裁決＋registry 擴張骨架 | 3 | ADR-078 | — | G-100 |
| S10-S01 | WS-A | framework-aware routes | 14 | ADR-079 | S00 | G-101 |
| S10-S02 | WS-A | 動態分派／跨語言橋接合成 | 18 | ADR-079 | S01 | G-102 |
| S10-S03 | WS-B | 可寫 namespace（write/mv/rm＋向量同步） | 10 | ADR-080 | S00 | G-103 |
| S10-S04 | WS-B | WebDAV 表面 | 8 | ADR-083 | S03 | G-104 |
| S10-S05 | WS-C | MCP live context | 12 | ADR-081 | S00 | G-105 |
| S10-S06 | WS-C | ukma-bot＋evolution 迴路 | 14 | ADR-082 | S05 | G-106 |
| S10-S07 | WS-D | installer 12 → 18+ targets | 8 | — | S00 | G-107 |
| S10-S08 | WS-D | Go SDK codegen | 6 | ADR-085 | S00 | G-108 |
| S10-S09 | WS-D | desktop app（獨立 workspace） | 10 | ADR-086 | S00 | G-109 |
| S10-S10 | WS-D | hosting 部署產物 | 5 | ADR-088 | S00 | G-110 |
| S10-S11 | WS-D | 遠端資源 watches | 6 | ADR-084 | S00 | G-111 |
| S10-S12 | WS-E | Profile C 三方等價複跑 | 5 | — | S00 | G-112 |
| S10-S13 | WS-E | LoCoMo 級評估發布 | 8 | ADR-087 | S00（語料授權為外部依賴） | G-113 |
| S10-S14 | ALL | 契約閉合＋claim 層級推導 | 4 | ADR-078 | S01..S13 | G-114 / G-115 |

> 並行策略：WS-A（S01/S02）與 WS-B/C/D 的切片相互獨立，可並行；S14 收尾。WS-A 是最長路徑（32 人日）。

---

## 4. 切片細則（每切片的設計要點與驗收）

### S10-S00 基線裁決＋registry 擴張骨架（WS-A，3 pd）

- 固化基線 commit 與 registry 快照；登記 Phase 10 全部新 ADR（ADR-078..088 草稿→accepted 排程）。
- **ADR-078（registry 擴張治理）**：預估新增 **17 操作**（`code.list_routes`；`namespace.write/move/remove`；`live.register/unregister/list/status/sync/find/mount/unmount/mounts/invoke`；`document.watch/unwatch/watch_list`）→ 177 操作；**3 個新 scope**（`namespace.write`、`live.read`、`live.invoke`）→ 29；**4 個新錯誤碼**（`LIVE_UNREACHABLE`、`LIVE_INVOKE_DENIED`、`WATCH_INVALID_TARGET`、`NAMESPACE_PATH_RO`）→ 47；**7 個新事件**（`namespace.written/moved/removed`、`live.catalog.synced`、`live.tool.invoked`、`document.watch.refreshed`、`document.watch.stale`）→ 51。最終數以 S14 收口為準。
- 每個新 ADR 凍結：行為契約、wire 加法、scope/錯誤/事件、五類測試清單。

### S10-S01 framework-aware routes（WS-A，14 pd）

- **新節點/邊種類**（`graph-engine` 型＋wire schema 加法）：`route` 節點；`references`（route→handler）與 `navigates`（發送處→目標屏）邊；每邊帶**邊級別**（`route_literal`／`route_inferred`，INV-11）。
- **每框架 spec 資料**（宣告式，擴展現有 `LanguageSpec` 模式——資料變更而非新邏輯）：Django、Flask、FastAPI、Express、Elysia、NestJS、Laravel、Drupal、CodeIgniter、Rails、Spring、Play、Gin/chi/gorilla/mux、Axum/actix/Rocket、ASP.NET、Vapor、Astro（17 組 spec；與 CodeGraph 公開表格逐組對照）。
- **路由導航**：Expo Router（`app/` 屏＋`+api` 端點＋`router.push/replace/navigate` 與模板 href）、Next.js（App Router `page.tsx`／Pages Router、`[slug]`→`:slug`、`proxy.ts`/`middleware.ts` 關聯）——**只讀字面量目的地**；計算式或無對應 route 的路徑**留未解析**，標記不猜；markup 裡的連結標 `route_inferred`。
- **暴露**：`get_ai_context`／`get_curated_context` 輸出含 route 綁定（查 handler 呼叫者時浮現 URL pattern）；新操作 `code.list_routes`。
- **驗收**：每框架 golden fixture（含負例：計算式目的地不解析）；parity 測試對照 CodeGraph 公開文件宣告的節點/邊形狀（量測級，非 kernel byte 對齊——沿用 ADR-063 立場，ledger 明記）。

### S10-S02 動態分派／跨語言橋接合成（WS-A，18 pd）

- **synthesis 模組**：`code-intelligence/src/synthesis/`，於 extraction 後跑一組 per-language synthesizer；只**新增**帶級別標籤的節點/邊，不改動靜態解析結果；INV-11 以測試固化（`dynamic` 永不標 `static_exact`；含合成邊 ⇒ completeness `partial` 或逐邊標記）。
- 合成器清單（每項獨立 feature 旗＋golden fixture）：
  1. **callback 合成**（JS/TS 事件 handler、Go func field——對照 CodeGraph 的 callback/func-field synthesizer 形狀）；
  2. **event emitter 對**（靜態事件 key 的 emit→subscribe；RN、ohos `emitter`、Expo）；
  3. **iOS/RN 橋接**（Swift↔ObjC bridging、legacy bridge、TurboModules、Fabric view component、Paper 時代 `requireNativeComponent`/`RCT_EXPORT_VIEW_PROPERTY`/`@ReactProp` 宣告→component/property 節點）；
  4. **Expo Modules 與 Tauri**（`invoke('x')`↔`#[tauri::command]`／typed `commands.x()` 與自訂 wrapper 的 event 雙向橋）；
  5. **React re-render 跳躍**（state→`build()`/render 的合成邊，靜態 key 為限）；
  6. **interface→impl 解析**（已有 `code.find_implementors` 基礎上，補 type-alias／模板實例化層級的解析嘗試，失敗保持未解析）。
- **效能護欄**：synthesizer 有時間預算；大規模倉庫（TS/Vue 型）全量重建設最小間隔（對齊 CodeGraph `SYNTH_MIN_INTERVAL_MS` 語意），超時邊**延後**且輸出標記邊齡（staleness banner 語意與現有 MCP banner 一致）。
- **驗收**：每合成器正／負／授權／版本／失敗路徑五類測試；性能 guard 測試（10k 檔級 fixture 的時延上界）；INV-11 專測（`synthesis_honesty` test suite）。

### S10-S03 可寫 namespace（WS-B，10 pd）

- **語法延伸**（ADR-080）：`ukma://<tenant>/<project>/<domain>/...` 的 domain 擴為 memory／session／skill／rule／document／live（live context 節點）。**代碼域（code）永遠唯讀**——`code/...` 路徑的寫入回 `NAMESPACE_PATH_RO`（INV-05/08：記憶與 namespace 永不成為代碼權威；寫代碼知識走 `code.index_files` 管道）。
- **三個新操作**：`namespace.write`（etag CAS＋冪等鍵）、`namespace.move`（原子；向量 URI 更新）、`namespace.remove`（向量刪除同步）。
- **向量同步**：經 `VectorPort`（delete-on-remove、update-uri-on-move、re-embed-on-write）；同步失敗 ⇒ 操作失敗並回滾，**不得**留下內容/向量漂移（INV-12）。
- **安全**：自有 tenant 規則（跨 tenant ⇒ `CROSS_SCOPE_DENIED`，非空結果）；ACL 過濾；隱私占位（寫入時掩碼語意沿用 ADR-069）；事件 `namespace.written/moved/removed`。
- **驗收**：五類測試＋`ukma-integration` e2e（寫→搜→移→再搜→刪→不可搜；kill -9 中途重放 outbox）。

### S10-S04 WebDAV 表面（WS-B，8 pd）

- `ukma-server` 新 feature `webdav`（預設 off）：`PROPFIND/GET/PUT/DELETE/MOVE/MKCOL` 映射到 `ukma://` namespace 操作；bearer auth；read-only 模式旗（只放行 GET/PROPFIND）；**只實作這六個 method**（DAV 擴充不宣稱，誠實邊界）。
- **驗收**：WebDAV client 對照測試（六 method 正路徑）、ACL 負例、失敗路徑（衝突 etag、跨 scope、read-only 越權）、feature-off 時 404 行為測試。

### S10-S05 MCP live context（WS-C，12 pd）

- **新 domain `live`**（ADR-081）：`live.register`（stdio／Streamable HTTP 兩種 transport；handshake＋工具目錄發現；不可達 ⇒ `LIVE_UNREACHABLE`，**不靜默 degrade**，INV-06）、`live.unregister`、`live.list`、`live.status`（可達性探測）、`live.sync`（目錄再同步＋受影響 mount 回報）、`live.find`（工具目錄語意搜尋，走 retrieval-engine；離線 static fallback）、`live.invoke`、`live.mount/unmount/mounts`。
- **mount 語意**：工具以 artifact 存於 memory 域（provenance＋版本），掛在 namespace 的 `live/` 下；**read-only 掛載工具在 read 時透明執行**；非 read-only／破壞性工具**須顯式 invoke**（`live.invoke` 需 `live.invoke` scope＋確認旗；拒絕 ⇒ `LIVE_INVOKE_DENIED`）。
- **驗收**：fixture MCP server（一 read-only＋一寫工具）e2e：註冊→同步→find→mount→透明讀→顯式寫→不可達→unregister；五類測試。

### S10-S06 ukma-bot＋evolution 迴路（WS-C，14 pd）

- `apps/ukma-bot`：envelope 客戶端（ADR-082、INV-13）——`ukma bot chat`：session append → 上下文組裝（`get_ai_context`＋`memory.search`）→ LLM 經 intelligence-core LLM port（離線 degrade 為無 LLM 的純檢索回覆＋標記）→ 回覆；**不宣稱自主多步 agent**。
- **evolution 迴路**：session commit → 自動萃取（≥3 種記憶，可審查可逆）→ `register_procedure_candidate` → `review_procedure` → `record_procedure_outcome` → skill/rule 提升（ADR-072 artifact 鏈）。
- **驗收**：harness 測試（固定 transcript→固定檢索＋固定 LLM fixture；**disclosure 欄明寫 reader model 缺席或 judge 版本**）；evolution 全鏈 e2e（candidate→review→outcome→skill 提升→再召回）。

### S10-S07 installer 12 → 18+ targets（WS-D，8 pd）

- 新目標（每目標 = `agents.rs` 一筆資料＋config format＋偵測＋merge 寫入＋規則檔）：`qwen-code`、`kimi-code`、`qoder`、`pi`、`ibm-bob`、`factory-droid`、`grok-build`、`dsh`（深潛 harness，與 `dsh-ukma` plugin 連通）、`copilot-jetbrains`（**決策點**：無檔案型 MCP 目標 ⇒ 保持 documented-skip 並在 README 誠實標註，不算完成目標）。
- 每目標：merge 寫入（他鍵保留）、重跑 no-op、`--dry-run`、uninstall 對稱、`agent-rules/<id>/UKMA.md`。
- **驗收**：每目標 fixture 測試（正：寫入形狀；負：使用者自有鍵保留；dry-run 不寫；uninstall 還原）；README 目標表更新。

### S10-S08 Go SDK codegen（WS-D，6 pd）

- `scripts/gen_contracts.py` 增 Go 產物：`sdk/go/ukma_operations.go`（registry 派生的操作型＋請求/回應結構）＋最小 client（HTTP envelope＋錯誤映射）；與 TS codegen 同等 gate（diff 驗證）。
- **驗收**：`go test ./sdk/go/...`（envelope 正/負/錯誤映射）；codegen 再產出 diff 為空；`go vet` 乾淨。

### S10-S09 desktop app（WS-D，10 pd）

- `desktop/` **獨立 workspace**（ADR-086、INV-15；自身 Cargo.toml，排除於主 workspace SBOM）：單一 webview 依賴＋webview 殼；**子進程模型**——啟動 `ukma` 二進位（SHA-256 驗證 bundled 資產）、綁定 loopback、載入本地 web-studio（ADR-076 靜態、無 bundler）。
- **驗收**：build＋smoke（啟動→health→載入 studio→關閉）；**不宣稱簽名分發／應用商店**（誠實邊界）；主 workspace SBOM diff 為空（INV-15 測試）。

### S10-S10 hosting 部署產物（WS-D，5 pd）

- `Dockerfile`（多階段）＋`docker-compose.yml`（ukma-server＋可選 Profile C 服務組）＋`docs/deployment/hosting.md`（自託管 runbook：auth 配置、TLS、多租戶預設、健康檢查、回滾）。
- **誠實邊界**：自託管部署產物；**不宣稱 SaaS 運營**（無託管服務）。
- **驗收**：docker build smoke（CI job）；compose 起服→health→API key 登入→namespace ls；文件 review。

### S10-S11 遠端資源 watches（WS-D，6 pd）

- `document.watch/unwatch/watch_list`（登記遠端 URI＋排程；`WATCH_INVALID_TARGET` 負例）；`ukma-worker` 新 watch job 型（lease/retry/checkpoint/resume 沿用現有 job 語意）；刷新＝re-ingest 產新 revision（舊 revision 可追溯）；事件 `document.watch.refreshed/stale`。
- **驗收**：五類測試（排程觸發、失敗重試、kill 恢復、ACL 過濾、stale 事件）。

### S10-S12 Profile C 三方等價複跑（WS-E，5 pd）

- 以 `tools/profile-c` pinned artifacts（versions.json 釘扎）起 PostgreSQL 16.4＋Qdrant 1.20.0＋Neo4j 5.26.0；重跑 ADR-062 parity suite；產出 `evidence/s-profilec/`（含環境指紋＋輸出 hash）。
- **與 ADR-062 基線 diff**：預期行為零差異；任何 delta 逐條 adjudicate 入 ledger。
- CI job（ubuntu runner 以 docker 起三服務；無 docker 的 runner skip 並標 `services: skipped`，不宣稱覆蓋）。
- **驗收**：G-112（新證據存在＋diff 報告＋CI 狀態）；README「誠實邊界」Profile C 行更新為兩份獨立證據。

### S10-S13 LoCoMo 級評估發布（WS-E，8 pd）

- **授權門控取得腳本**（ADR-087、INV-14）：官方 LoCoMo（與 LongMemEval）依授權裁決＋SHA-256 釘扎下載入本地快取（**不入庫**）；授權前 CI 跑 `benchmark/locomo/sample.json` 並標 `corpus: sample`。
- **兩臂報告**：(a) 檢索級（recall@k、p95；**disclosure 明寫無 reader model**——沿用 `tools/memory-eval` 的誠實格式）；(b) 可選 judge 臂（經 LLM port；judge 模型與版本入 disclosure）。
- **發布**：`docs/benchmarks/locomo-<date>.md`（方法、数字、與 OpenViking 公開結果的**口径差異聲明**——UKMA 預設為檢索級，OpenViking LoCoMo 為 end-to-end 含 reader LLM；judge 臂才是可比較口径）＋ `benchmark/README.md` 更新。
- **閉合 M9-S16-T8**：授權裁決落地後，把 CI job 從 sample 切到全量語料（或維持 skip 並把裁決寫入 STATUS）。
- **驗收**：G-113（報告 diff 可重現＋disclosure 欄存在＋授權狀態欄一致）。

### S10-S14 契約閉合＋claim 層級（ALL，4 pd）

- registry 收口（177 操作／29 scopes／47 errors／51 events，以 S00 估為基、實測為準）；wire schema 再生成＋TS/Go codegen diff；coverage_matrix＋claim_level gate；`STATUS.md` 與 `implementation-status.yaml` 增補 Phase 10 段落；全 gate 重跑。

---

## 5. Gate 表（命令＋證據路徑）

| Gate | 名稱 | 命令 | 證據 |
|---|---|---|---|
| G-100 | 基線裁決乾淨 | `cargo fmt --all -- --check && cargo check --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace --all-targets --no-fail-fast && cargo run -p ukma-contract-check` | `evidence/s00/` |
| G-101 | routes golden 對齊 | `cargo test -p code-intelligence --test routes_golden && cargo test -p ukma-integration --test routes_e2e` | `evidence/s01/` |
| G-102 | 合成誠實＋效能護欄 | `cargo test -p code-intelligence --test synthesis_honesty --test synthesis_perf` | `evidence/s02/` |
| G-103 | 可寫 namespace 端到端 | `cargo test -p ukma-integration --test namespace_write` | `evidence/s03/` |
| G-104 | WebDAV 表面 | `cargo test -p ukma-server --features webdav --test webdav` | `evidence/s04/` |
| G-105 | live context 端到端 | `cargo test -p ukma-integration --test live_context` | `evidence/s05/` |
| G-106 | bot harness＋evolution 全鏈 | `cargo test -p ukma-bot --test harness --test evolution_chain` | `evidence/s06/` |
| G-107 | installer 全目標 | `cargo test -p ukma-cli --test installer_targets` | `evidence/s07/` |
| G-108 | Go SDK | `cargo run -p ukma-contract-check -- --gen-go-check && (cd sdk/go && go vet ./... && go test ./...)` | `evidence/s08/` |
| G-109 | desktop smoke＋SBOM 隔離 | `cargo test -p ukma-desktop --test smoke && cargo run -p ukma-release-evidence -- --check`（主 SBOM 組成分不變） | `evidence/s09/` |
| G-110 | hosting build | docker build smoke＋compose health（CI job） | `evidence/s10/` |
| G-111 | watches job | `cargo test -p ukma-worker --test watch_jobs && cargo test -p ukma-integration --test watch_e2e` | `evidence/s11/` |
| G-112 | Profile C 複跑 | `tools/profile-c` 全套＋parity suite＋diff 報告 | `evidence/s12/` |
| G-113 | LoCoMo 評估 | `scripts/run_memory_eval.ps1`（sample 或授權後全量）＋judge 臂（若启用）＋報告 diff | `evidence/s13/` |
| G-114 | 契約閉合 | `cargo run -p ukma-contract-check && cargo run -p ukma-wire-schema -- --check` | `evidence/contract/` |
| G-115 | claim 層級推導 | `cargo test -p ukma-integration --test claim_level` | `evidence/claim/` |

> 新 workflow：`.github/workflows/phase10-gates.yml`（仿 `phase9-gates.yml`；G-100 為所有 job 的 `needs` 基線）。

---

## 6. 中斷可續接（resume 語意）

1. **狀態詞彙**：`proposed | ready | in_progress | implemented | verified | done | blocked`；`deferred` 僅用於外部依賴（如語料授權）。
2. **Resume 程序**：
   1. 讀 `plan.yaml`，取**所有 deps 皆 done 的第一個未 done 切片**（拓撲序；WS 間獨立可並行）。
   2. 對該切片跑 gate 命令：通過且 ledger 齊 ⇒ 可確認 `done`；否則退回 `in_progress` 並記錄原因。
   3. 每個狀態變更**必寫** `ledger/<slice>.yaml`（decision / changes / tests / license / timestamp / operator）。
   4. `blocked: await-adr` 的切片在 ADR accepted 前不得開工。
3. **證據**：gate 輸出存 `evidence/<slice>/`（JSON/JSONL＋SHA-256）；報告類（S12/S13）以「兩次運行 diff 為空」驗證可重現。
4. **對外聲明**：`docs/phase10-gap-closure/STATUS.md`（每切片一行的總表，仿 Phase 9 STATUS）；收口後更新 README「目前狀態」與 `implementation-status.yaml` 的 Phase 10 段落。

---

## 7. 本階段誠實邊界（對外聲明用）

- **routes/bridges 覆蓋**：per-framework golden fixture 量測對照 CodeGraph 公開文件的形狀；**非**對照其 Rust kernel byte 行為（立場同 ADR-063）。
- **WebDAV**：僅六個 method；DAV 擴充不宣稱。
- **bot**：chat harness＋evolution 迴路；**不宣稱**自主多步 agent 或長程規劃。
- **desktop**：未簽名的平台組；**不宣稱**應用商店分發或 code signing 已完成。
- **hosting**：自託管產物；**不宣稱** SaaS 運營。
- **LoCoMo 報告**：預設檢索級（無 reader model）；與 OpenViking 的 end-to-end 數字**不可直接比較**，除非跑 judge 臂（disclosure 必列 judge 模型與版本）。
- **8 個新 agent 目標**：merge 寫入配置檔；目標端 hook 行為因 agent 而异（與現有 12 目標同等級聲明）。
- **JetBrains**：依 S10-S07 決策點結果，可能保持 documented-skip。
