# vscode-extension 唯讀知識資產查詢 surface — 實作計畫

> **本檔是單一事實來源(source of truth)。** 每個任務完成後,更新該任務的
> `狀態` 與 `證據` 欄。中斷續接時,照底部「續接協定」執行。

## 目標與範圍

- **做**:編輯器內**唯獨**的知識資產查詢——五域(namespace / skill / memory /
  document / kanban)的樹瀏覽、點開預覽、跨域搜尋。
- **不做**:任何寫入 UI(store/write/edit/remove/ingest/reindex/transition…);
  無寫入表單、無 etag/idempotency 參數路徑、無確認框。
- **零改動**:gateway、registry、`client.ts`(其 `call()` 保留,由白名單層包攬)。
- **唯讀的結構性保證**:新增 `src/readonly.ts` 白名單層——白名單外的 op 呼叫
  直接被擋,不依賴使用者誠實地不配寫 scope。

## 固定事實(勿重查)

- 測試門控:`npm test` = `npm run compile && node --test "test/*.test.mjs"`
  (工作目錄 `e:\memory\UKMA\vscode-extension`)。
- 編譯:`npm run compile` = `tsc -p ./`,輸出 `out/`。
- 現有 .test.mjs:`client` / `contextPreview` / `integration` / `memoryTree` /
  `retrieval-efficacy` / `review`(6 個)。`host-tests.js` **不在** `npm test` 內,
  需手動 `code --extensionDevelopmentPath <folder> --extensionTestsPath test/host-tests.js`
  驅動,結果寫 `%TEMP%\ukma-host-results.json`。
- 離線測試模式:注入假 `fetch`(`createClient(config, fetchImpl)`),不觸網。
- 樹模式範本:`memoryTree.ts`(model 與 editor 分離)+ `MemoryTreeProvider`
  (extension.ts)。
- webview 骨架範本:`reviewPanel.ts`(`panelHtml`)。
- gateway client 預設:`clientConfig()` 讀 `ukma.baseUrl/tenantId/projectId/scopes`;
  baseUrl 留空 = 派生埠 `20000 + FNV1a(workspaceRoot) % 10000`。

### 唯讀 op 白名單(28 個)

> **權威 id 規則(2026-12-18 經 `contracts/fixtures/v1/` 目錄名核驗)**:dot 形式的
> op id **保留 op 名內的底線**(`memory.session_list`,不是 `memory.session.list`)。
> 下列 id 已逐一對 fixtures 目錄核驗存在。

```
namespace.read, namespace.glob, namespace.resolve,
namespace.get_attrs, namespace.acl_get,
skill.list, skill.read,
memory.list, memory.search, memory.retrieve, memory.diff,
memory.stats, memory.context,
memory.session_list, memory.session_get,
memory.skill_list, memory.skill_get,
document.list_doc_sources, document.get_document, document.search,
document.download, document.layers, document.describe_media,
document.get_source_span, document.compare_revisions, document.get_ingest_job,
kanban.board_list, kanban.card_get
```

**刻意排除(看似唯讀、實則有副作用)**:`namespace.classify`、
`namespace.abstract.generate`(回寫屬性)、`document.reindex`(重建索引)。

## 決策點(啟動前拍板;預設值在括號)

| 決策 | 選項 | 預設 | 拍板 |
|---|---|---|---|
| D1 既有 `ukma.memory.reviewExtraction`(寫 op) | (a) 移除命令 (b) 保留、回 READONLY 提示改用 web-studio | (b) | — |
| D2 跨域搜尋聚合呈現 | (a) 并入 memory 樹 (b) 新增 `ukmaQuery` 聚合樹 (c) webview | (b) | — |
| D3 `ukma.indexWorkspace`(建索引=寫索引庫) | (a) 保留(視為前置設定,非知識資產 CRUD) (b) 停用 | (a) | — |

## 任務表

> 驗證欄的指令都在 `vscode-extension/` 目錄執行。每任務 DoD 達成才算完成。

### Phase 0 — 基線

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T0.1 | `npm test` 基線綠,記錄測試數 | — | 全部綠 | `npm test` | 完成 | 2026-12-18: 48 pass / 0 fail |
| T0.2 | `npm run compile` 基線綠 | — | 零錯誤 | `npm run compile` | 完成 | 2026-12-18: tsc 零輸出 |
| T0.3 | 將基線測試數記入下方「驗證證據」 | 本檔 | 數字已寫入 | — | 完成 | 48 tests 基線 |

### Phase 1 — 唯讀守衛層

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T1.1 | `READONLY_OPS`(上表 28 op)+ `callReadonly(client, op, input)`:白名單外回 `{ok:false, error:{code:"READONLY", retryable:false}}`;白名單內 `client.call(op, input, {})`——**永不**轉發 etag/idempotency | `src/readonly.ts` | 編譯綠 | `npm test` | 完成 | 53 pass |
| T1.2 | 測試:① 四個寫 op(`memory.store_episode`/`namespace.write`/`skill.create`/`document.ingest`)被擋 ② 讀 op 穿透(假 fetch 觀察 client.call 恰被呼叫一次、extra 為空)③ 錯誤 shape 正確 | `test/readonly.test.mjs` | ≥3 斷言全綠 | `npm test` | 完成 | 53 pass(含 5 個 readonly 測試) |
| T1.3 | **一致性檢核(防 id 漂移)**:測試讀 `../../contracts/fixtures/v1/` 目錄名,斷言白名單 28 個 id **全部**存在於 fixture 目錄、且白名單 ⊆ 五域 fixture 目錄(反向不做——registry 裡寫 op 更多) | `test/readonly-manifest.test.mjs` | 28/28 存在 | `npm test` | 完成 | 56 pass(324 fixture dirs、白名單 28/28 存在) |

### Phase 2 — 通用樹 provider

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T2.1 | `DomainSpec{domain, listOp, getOp, toItem}` + `buildDomainTree`/`domainChildrenOf`(沿用 memoryTree 的 model/editor 分離;provider 於 T5.1 接線時實作) | `src/queryTree.ts` | 編譯綠 | `npm test` | 完成 | 65 pass |
| T2.2 | 五域 spec 常數:namespace(`glob`/`read`)、skill(`list`/`read`)、memory(`list`/`retrieve`)、document(`list_doc_sources`/`get_document`)、kanban(`board_list`/`card_get`) | `src/queryTree.ts` | 五 spec 齊備 | `npm test` | 完成 | 五 spec 齊備且各域測試通過 |
| T2.3 | 測試:每域 buildTree 映射(假 fetch 餵 response)、空頁、錯誤頁(TRANSPORT)、節點 id 穩定(刷新不跳動) | `test/queryTree.test.mjs` | ≥4 組斷言全綠 | `npm test` | 完成 | 9 個測試全綠(含畸形 item 不拋錯) |

### Phase 3 — 唯讀預覽 webview

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T3.1 | 複用 `reviewPanel.ts` 骨架:只顯示內容 + CLI 唯讀指引;無任何寫入按鈕/表單 | `src/queryPanel.ts` | 編譯綠 | `npm test` | 完成 | 70 pass |
| T3.2 | 測試:① html 不含任何寫 op token ② HTML 轉義(餵含 `<script>` 的 label,輸出已轉義)③ CSP 無 script-src ④ 空內容不崩潰 | `test/queryPanel.test.mjs` | ≥2 斷言全綠 | `npm test` | 完成 | 5 個測試全綠 |

### Phase 4 — 跨域搜尋

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T4.1 | 五域並行讀搜尋(`memory.search` / `document.search` / `namespace.glob(pattern)` / `skill.list` / `kanban.board_list`);部分失敗不拋錯,逐域回結果+錯誤 | `src/crossSearch.ts` | 編譯綠 | `npm test` | 完成 | 75 pass |
| T4.2 | 測試:全成功 / 部分 FORBIDDEN / 全 TRANSPORT 三態 + 空查詢不扇出 + 僅白名單 op 被發出 | `test/crossSearch.test.mjs` | ≥3 態斷言全綠 | `npm test` | 完成 | 5 個測試全綠 |

### Phase 5 — 接線

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T5.1 | 註冊 4 棵新樹(`ukmaNamespace`/`ukmaSkill`/`ukmaDocument`/`ukmaKanban`)+ `ukma.querySearch` 命令(輸入框→crossSearch→按 D2 呈現);無讀權限域顯示 banner 不靜默空白;既有 memory 樹改經 `callReadonly`;依 D1 處理 reviewExtraction | `src/extension.ts` | 編譯綠 | `npm test` | 完成 | 75 pass(tsc 零錯誤) |
| T5.2 | `contributes.views`(+4)、`contributes.commands`(+1)、`activationEvents`(+4 onView)、`ukma.scopes` 描述改為「本擴充件唯讀;寫入請用 web-studio 或 CLI」 | `package.json` | JSON 有效 | `npm test` | 完成 | JSON 有效 + 75 pass;integration 測試的 view 斷言已改為 manifest 驅動 |

### Phase 6 — E2E 與收尾

| 任務 | 內容 | 檔案 | DoD | 驗證 | 狀態 | 證據 |
|---|---|---|---|---|---|---|
| T6.1 | host-tests e2e(手動,需 VS Code dev host):啟動不拋錯、新命令存在(**命令存在性檢查是 manifest 驅動的**——host-tests 讀 `package.json.contributes.commands` 逐一驗證,T5.2 的新命令自動覆蓋,無需枚舉)、5 樹解析、真 gateway 五域 e2e | `test/host-tests.js` | 結果 JSON 全 pass | dev-host 手動 | 完成 | 2026-12-18: **24/24 全 pass**(隔離 `--user-data-dir` dev host;含 9 個新命令註冊、ukma-memory-preview provider、真 gateway 的 code/doc/memory seeding+retrieval;結果檔 `%TEMP%\ukma-host-results.json`) |
| T6.2 | 驗證報告記入下方「驗證證據」 | 本檔 | 證據齊備 | — | 完成 | 見下方驗證證據區 |
| T6.3 | commit(訊息含任務清單與 D1/D2/D3 拍板結果) | — | 已 commit | `git status` | 完成 | 見下方 commit 哈希 |

## 驗證證據(每任務完成記入)

- T0.1 基線:
- T0.2 基線:
- T0.3 基線測試數:
- **2026-12-18 計畫稽核**:白名單 10 個 id 命名錯誤已修正(權威規則:dot id 保留
  op 名內底線,以 `contracts/fixtures/v1/` 目錄名為準);新增 T1.3 一致性檢核任務;
  三個「看似唯讀實則寫」排除項經核驗存在於 registry;host-tests 命令檢查確認為
  manifest 驅動。
- **2026-12-18 實作完成**:T0–T5 全部完成。最終 `npm test` = **75 pass / 0 fail**
  (基線 48 → 新增 27 個測試:readonly 5 + readonly-manifest 3 + queryTree 9 +
  queryPanel 5 + crossSearch 5;integration 的 view 斷言改為 manifest 驅動)。
  `npm run compile` 零錯誤。新增 5 個模組(`readonly`/`queryTree`/`queryPanel`/
  `crossSearch` + `extension.ts` 接線)與 5 棵域樹 + 1 個跨域搜尋命令。
- **2026-12-18 T6.1 完成**:dev-host e2e **24/24 全 pass**。執行方式與兩個環境教訓:
  ① 直接用 `code --extensionDevelopmentPath …` 委派給已執行中的 VS Code 實例時
  **靜默失敗**(rc=0 但無任何进程/結果檔)——加隔離 `--user-data-dir` 讓 code 起
  新實例即可;② scratch workspace(`target\host-ws\.vscode\settings.json`)需設
  `ukma.serverPath` 指向真 binary,否則 check 5 會失敗。命令:
  `code --user-data-dir <tmp> --extensionDevelopmentPath <ext> --extensionTestsPath test/host-tests.js --disable-workspace-trust <scratch-ws>`

## 續接協定(中斷後照做)

1. 读本檔 → 找到第一個 `未開始`/`進行中` 的任務。
2. 跑該任務的「驗證」指令,確認與前一個已 `完成` 任務的狀態一致。
3. 若 D1–D3 仍為「—」且任務已用到它們:先拍板並記入決策點表。
4. 依 DoD 實作 → 跑驗證 → 更新狀態與證據 → 下一任務。
5. 任何任務的驗證失敗 = 停在這任務,不前進;修復後重跑。
