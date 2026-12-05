# Phase 12 缺口分析：UKMA vs OpenViking 生態完備化（9 個缺口領域）

> 日期：2026-12-05。基線：Phase 11 收口（2026-12-05；183 操作 / 33 scopes /
> 40 錯誤碼 / 48 事件；spec 1.5.0 SCHEMA_CLOSED；contract-check 13,700 / 0
> failed；~178 suites / ~1,900 tests / 0 failed；38 workspace crates）。
> 對標依據：`OpenViking/docs/en/api/01-overview.md`（端點目錄）、
> `OpenViking/crates/ov_cli/src/cli/mod.rs`（`ov` CLI）、
> `OpenViking/openviking_gateway/tool_catalog.py`（MCP 工具集）。
> UKMA 側證據：`contracts/api/operation-registry.yaml`（183 操作）、
> `docs/four-domain-gap-closure/`（Phase 11 收口）、
> `docs/PHASE10_GAP_CLOSURE_PLAN.md`（G1–G13）、
> `docs/PHASE9_MEMORY_COMPLETENESS_PLAN.md`（B-01..B-14）。
> 所有 claim 由證據推導（INV-10）。

## 1. 背景

Phase 9/10/11 已把 OpenViking 的 27 個功能領域中 18 個完全對齊、5 個大部分
對齊（加權涵蓋率 ~76%；嚴格 18/27 ≈ 67%）。本 phase 閉合剩餘的 9 個缺口
領域：4 個完全缺失（Gateway、全域 snapshot、reindex、內容 metadata）＋
5 個部分缺失（FS cp/attrs/mkdir、skills find/validate/audit、rule search、
admin groups/memory-templates/user-freeze、Python SDK）。

## 2. 缺口清單（9 領域）

| # | 缺口 | 優先 | OpenViking 端點（01-overview.md 行號） | 缺失細節 |
|---|---|:--:|---|---|
| R | **Gateway LLM 代理** | P0 | L589–613（25-gateway.md）：`/gateway/admin/*`（upstreams CRUD＋test＋import-vlm、policies CRUD、keys list/issue/revoke/capture-reset、logs、overview、user/account data delete） | UKMA 是「agent→MCP→UKMA→模型 API」，無代理層。缺：upstreams CRUD/test/import-vlm、context-profile 政策（budget/fallback/timeout）、gateway keys＋capture、管理日誌、代理數據面（OpenAI-compatible `/v1/chat/completions`、`/v1/models`） |
| Y | **全域 snapshot** | P1 | L492–501（11-snapshot.md）：commit/log/versions/restore/show/diff/diff-paths/ignore（GET/PUT/DELETE） | UKMA 僅有逐實體 revision（`document.compare_revisions/invalidate_revision`）＋刪除台帳，無全域 named commit。缺：全域 commit、history（log）、per-URI versions、show、restore、diff、diff-paths、ignore rules |
| Z | **reindex** | P1 | L405：`POST /api/v1/content/reindex`（rebuild semantic or vector indexes） | 無 `reindex` 操作；索引只能隨 ingest 建立，無法對已存來源重建 semantic/vector 索引 |
| AA | **內容 metadata（tags/attrs）** | P2 | L375–376（`fs/attrs`、`fs/attrs/set_tags`）、L402–403（`content/set_tags`、`content/batch_set_tags`，1–50 URIs） | 無 `set_tags`/`batch_set_tags`/`attrs`；search 無法按 tag/attr 過濾 |
| A | **viking:// FS 補完** | P2 | L377（`fs/mkdir`）、L379（`fs/cp`，copy together with its vector records） | `namespace.write/move/remove` 已有；缺 `copy`（含向量記錄）、`mkdir`（顯式目錄節點）、FS `set/get attrs` |
| D | **skills 補完** | P2 | L411–418（`skills`、`skills/find`、`skills/validate`、`skills/{name}/audit`） | `memory.skill_register/skill_list` 已有；缺 `find`（搜尋）、`validate`（資料校驗）、`audit`（所有權＋變更史） |
| E | **rules 補完** | P2 | L459–460、L468–469（`rules/compile`、`rules/search`） | `memory.rule_compile` 已有；缺 `rule_search`（依任務上下文檢索適用規則） |
| N | **admin 補完** | P2 | L543–545（memory-templates list/read/publish/delete）、L562（`users/{id}/frozen-file` PUT freeze/unfreeze）、L565–570（groups CRUD＋members list/add/remove） | `system.account_*/user_*/acl_*/key_*` 已有；缺 groups（CRUD＋members）、memory-templates（defaults/override/restore）、user freeze（soft lock） |
| V | **Python SDK** | P1 | L23–27（`pip install openviking-sdk`，`SyncHTTPClient`）、L40（`sdk/go` module）、L79–83（`@openviking/sdk`） | Go SDK（ADR-085 codegen）＋TS codegen 已有；缺 Python SDK |

## 3. 設計邊界（本 phase 不打破；延續 Phase 11 §3）

1. domain 保持 model-free（ADR-065）；LLM 只經 composition 層 adapter
   （ADR-090、INV-16）；
2. 缺失後端／引擎／授權 ⇒ fail closed（INV-06），永不靜默 degrade 或假 provider；
3. 租戶／項目隔離、單一 writer owner（fencing）、etag CAS、冪等鍵、outbox
   語義（INV-07）；
4. 不新增第三方 dependency；新增 crate 限 in-workspace 且零第三方 dependency
   （SBOM Ed25519 簽章組成不變；新 adapter 重用 workspace 內現有 crate，
   如 `ureq`）；
5. own-tenant 邊界（INV-12）：所有 gateway 配置、snapshot、metadata、FS
   寫入均限 own-tenant；
6. privacy 管道（M9-S08）：capture 記錄與 upstream 憑證一律經既有
   遮蔽／at-rest 加密機制。

## 4. Non-goals（明確不做）

- managed/SaaS gateway（ADR-088 維持：self-hosted only）；
- 代理 streaming（v1 非 streaming；streaming 留後續 phase，誠實標記）；
- 跨租戶 gateway 路由／多租戶 key 池；
- snapshot 壓縮／delta 編碼／自動淘汰（retention 手動＋可選 TTL 政策留後續）；
- GPU/cuVS、SAST/DAST、build/test 執行、ONNX runtime；
- Python SDK 的 managed 託管宣稱（純 codegen 客戶端）。

## 5. 缺口 → 切片映射

見 `PLAN.md` §7（9 缺口 → S12-S01..S15）。

## 6. 收口後預期（估算；最終數由 S12-S17 adjudicate）

- 27 個功能領域：22 完全涵蓋、0 部分、5 未涵蓋 → 22 完全；加權涵蓋率
  (22×1)/27 ≈ 81.5%，另 5 個領域為 UKMA 獨有超集（Code Intelligence、
  Pro security、Traceability、Fractal Memory 深度、peers 等）。
- 新操作 48 個（183 → 231 總計）；新域 `gateway`（18 ops）；
- 新 scope 4（33 → 37）、新錯誤碼 5（40 → 45）、新事件 12（48 → 60）；
- 第 4 個 SDK 表面（Python，stdlib-only codegen）。
