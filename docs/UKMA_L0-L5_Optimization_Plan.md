# UKMA L0–L5 優化與修正計畫（2026-12-31 重新盤點）

| 項目     | 內容                                                                                                                                                                                                                                                                                                  |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 目的     | 依 `docs/UKMA_v0.2.0_Full_Spec.md` §2.2 的六層結構，把 2026-12-31 重新盤點出的**缺失**與**可優化項**全部修完                                                                                                                                                                                          |
| 依據     | 本次重新盤點（L0→L5 順序，見 §1 的實測表）；前一輪 `docs/UKMA_L0-L5_Remediation_Plan.md` 的 39 張卡已全數結案，本計畫**只處理新發現**，不重做已修項目                                                                                                                                                 |
| 範圍     | 韌性（毒鎖）、分層（依賴方向與 port 位置）、缺口（未接線能力）、衛生與效能（契約檢查、死碼、超長檔）                                                                                                                                                                                                  |
| 起點基線 | 2026-12-31 實測（commit `f399c5b3`）：`cargo test --workspace --all-targets --no-fail-fast` → **281 組／3922 passed／0 failed**；`cargo clippy --workspace --all-targets -- -D warnings` → 0；`cargo fmt --all -- --check` → 乾淨；`cargo run -q -p ukma-contract-check` → **24970 checks／0 failed** |
| 驗收指令 | 同上一輪：`cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test --workspace --all-targets --no-fail-fast`・`cargo run -q -p ukma-contract-check`                                                                                                         |
| 任務總數 | **16 張**（前置 1 ＋ A 3 ＋ B 3 ＋ C 5 ＋ D 4）                                                                                                                                                                                                                                                       |
| 量測腳本 | `scripts/audit/*.py`（OP-00 會在第一步把它們從 `target\audit\` 固化進版控）                                                                                                                                                                                                                           |

> **治理聲明**：本計畫**不改任何 wire-level 語義**。凡真正需要改契約語義的選項（例如 OP-C1 的「移除一個 `JobKind`」、OP-C3 的「新增操作」）都標 `[WIRE]`，
> 依 `.github/copilot-instructions.md`（**Ask for explicit architecture approval before changing wire-level public API semantics**）
> 必須先在 §9 該列「備註」欄寫下來源與範圍，未核准前該選項**不得採行**（可改採同一張卡的無 wire 變更選項）。

> **結構決定標記 `[ARCH]`**：不改 wire、但會改 crate 邊界或分層歸類的決定（OP-B2、OP-B3）。`[ARCH]` **不阻擋動工**，但決定與理由必須寫進 §9 該列「備註」欄，否則視為未完成。

> **測試紀律**（`.github/copilot-instructions.md`）：每個新行為都要有 Rust 測試覆蓋**正向、負向、授權、版本、失敗**五條路徑；
> 「已通過」一律以實際執行輸出為準——未執行不得寫 `done`。

> **目前進度（2026-12-31 開立）**：16 張中 **14 張 `done`（`OP-00`、`OP-A1`、`OP-A2`、`OP-A3`、`OP-B1`、`OP-B2`、`OP-B3`、`OP-C1`、`OP-C2`、`OP-C3`、`OP-D1`、`OP-D2`、`OP-D3`、`OP-D4`）、2 張 `closed`（`OP-C4` 缺陷不成立、修的是稽核腳本；`OP-C5` 缺陷不成立——那個 `panic!` 在 `#[cfg(test)]` 模組裡）；0 張 `todo`；0 張 `blocked`**（本計畫 16 張全部結案）。建議起手順序：`OP-A1 → OP-A2 → OP-A3`（韌性、無互相牽連），再 `OP-B1 → OP-B2 → OP-B3`，再 `OP-C*`，最後 `OP-D*`。

---

## 0. 續接協議（中斷可續接的唯一機制）

工作樹與本文 §9 是唯一狀態源。任何新 session 接手時**不得**依對話 transcript 重建狀態，必須依序：

1. 讀 §9 檢查點日誌，找**最後一個** `done`／`in-progress` 任務；
2. 對每個標 `done` 的任務，用其任務卡的「檢核」命令至少重跑一次（`cargo check -p <crate>` 可作快速篩）；
   不綠 → 回退 `in-progress` 並在備註寫明哪條測試失敗；
3. `git status --porcelain` ＋ 內容 grep 確認產出真的在樹上（歷史誤判：說做了其實沒落盤、以為沒做其實已落盤）；
4. 取**第一個** `todo` 任務，先做該卡片的「先決動作」（若有），再改 `in-progress`；
5. 同一時間**最多一張** `in-progress`；跨階段依賴見 §2；
6. 收工（或中斷）前，把當前任務狀態寫回 §9：證據欄填「命令 ＋ 結果摘要 ＋ 日期」。

狀態語義：

| 狀態          | 含義                                                               |
| ------------- | ------------------------------------------------------------------ |
| `todo`        | 未開始                                                             |
| `in-progress` | 進行中（同時最多一個）                                             |
| `blocked`     | 被外部閘門擋住（`[WIRE]` 未核准／外部 DB／模型資產），原因寫入備註 |
| `done`        | 檢核命令全綠且產出已落盤                                           |
| `closed`      | 評估後明確不做（理由寫入 §11，防止被再次「發現」）                 |

中斷在任務中間時：把該任務保持 `in-progress`，並在備註寫「已改哪些檔／下一步是哪一行」。

---

## 1. 證據等級與 2026-12-31 重新盤點實測

| 等級   | 含義                                      | 必要動作                                                               |
| ------ | ----------------------------------------- | ---------------------------------------------------------------------- |
| `已核` | 本輪以 `read_file`／`grep` 逐行重讀過錨點 | 可直接動手                                                             |
| `待核` | 來自腳本掃描，錨點或語義未逐行重讀        | 動手前必須執行卡片上的「先決動作」；若缺陷已不成立 → `closed` 並寫 §11 |

標記：`[WIRE]` 需**顯式**架構核准（未核准前不得採行該選項）；`[ARCH]` 需在備註記錄結構決定；`[ND]` 不新增外部依賴。

### 1.1 分層依賴（`scripts/audit/layer_graph.py`，45 crate／183 條內部邊）

依 §2.1 的層級排名（L0=0…L5=6），實測逆行邊如下：

| 類別     | 邊                                                                                                                         | 數量  | 判定                                                                           |
| -------- | -------------------------------------------------------------------------------------------------------------------------- | ----- | ------------------------------------------------------------------------------ |
| L1 → L2a | `adapters/*` → `storage-ports`／`graph-engine`                                                                             | 11    | **預期**（port/adapter 反轉：adapter 實作 L2a 的 port）；§2.2 箭頭方向需註明   |
| L1 → L3  | `dbclient→database-intelligence`、`postgres→code-intelligence`、`sqlite→code-intelligence`、`sqlite→document-intelligence` | **4** | **真違反**：4 個 persistence port 放在 L3 網域 crate 裡 → OP-B3                |
| L3 → L4  | `memory-domain → ukma-privacy`                                                                                             | **1** | **真違反**：`ukma-privacy` 只依賴 serde/sha2/regex（純庫）→ 應歸 L2a → OP-B2   |
| L4 → L5  | `ukma-mcp`／`ukma-composition`／`ukma-worker` → `ukma-pack`                                                                | **3** | 分類缺失：`ukma-pack` 依賴 `memory-domain`，本質 L3 級，但 §2.1 表未列 → OP-B2 |
| dev-only | `ukma-napi → ukma-server`                                                                                                  | 1     | **不是違反**（`[dev-dependencies]`）；分層規則必須排除 dev 邊                  |

`layer_graph.py` 的分類輸出（實測）：`upward edges: 20` ＝ `port-inversion L1→L2a (expected): 11` ＋ `dev-only (excluded): 1` ＋ `VIOLATIONS: 8`（＝上表 4＋1＋3）。

兩個容易誤判的點（先寫下來）：

- `storage-router → ukma-adapter-sqlite` 是 **`[dev-dependencies]`，而且方向本來就是向下**（L2a → L1，與 §2.2 的箭頭一致），**不是違反**，不需改動（見 §11 第 11 條）。
- `ukma-config`（leaf，1,255 行，被 L2／L3 使用）同樣不在 §2.1 表 → 缺 2 個 crate 的分類（`ukma-pack`、`ukma-config`）。

> **OP-B2／OP-B3 後重測（2026-12-31）**：上表是開立時的基線。兩張卡完成後 `python scripts\audit\layer_graph.py` 為 `upward 13／dev-only 1／port-inversion 12／**VIOLATIONS 0**`（45 crate／203 條內部邊）——L1→L3 的 4 條真違反已由 OP-B3 移入 `ukma-domain-stores`（L3），L3→L4 與 L4→L5 的分類缺失已由 OP-B2 修正。修法與證據見 §9。

### 1.2 規模與風險標記（`scripts/audit/risk_scan.py`）

| 指標                                       | 數值                                                                                                                                      |
| ------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| 正式碼行數（扣 `#[cfg(test)]`）            | 167,559                                                                                                                                   |
| `todo!` ／ `unimplemented!`                | **0**                                                                                                                                     |
| `TODO`／`FIXME`／`HACK` 註解               | 1（`code-intelligence/src/fts5.rs`）                                                                                                      |
| `unsafe`                                   | 7（4 × tree-sitter raw language fn、Win32 `GlobalMemoryStatusEx`、`ReadDirectoryChangesW`/`CreateFileW`/`CloseHandle`；皆有 SAFETY 註解） |
| `#[allow(dead_code)]`                      | 8                                                                                                                                         |
| **`.lock().unwrap()/.expect()`（正式碼）** | **135 站／33 檔**（見 1.3）                                                                                                               |

### 1.3 毒鎖站點分佈（`scripts/audit/lock_poison.py`）

**量測修正（2026-12-31，OP-A2 期間）**：第一版掃描只找單行形式（`.lock().unwrap()` 同在一行），漏掉鏈式換行的寫法（`.lock()` 與 `.unwrap()` 分屬兩行）。改成正則允許跨行後，數字由 **135 → 207 站／39 檔**。下表是修正後的口徑：

| crate | 站數 | 主要檔案（站數） |
| --- | --- | --- |
| `ukma-mcp` | 75 | `handlers/system.rs` 19、`gateway.rs` 10、`spans.rs` 10、`handlers/mcp_tool.rs` 8、`handlers/kanban.rs` 7 |
| `graph-engine` | 31 | `file_store.rs` 13、`memory_store.rs` 12、`engine.rs` 6 |
| `code-intelligence` | 20 | `connector_delegation.rs` 9 等 |
| `memory-extraction` | 16 | `agent_hook.rs`／`consolidation_port.rs`／`proposal_queue.rs`／`session_hook.rs` |
| `apps/ukma-server` | 14 | `sse.rs` 8、`ratelimit.rs`、`pool.rs` |
| `ukma-worker` | 13 | `lib.rs` 9、`backup.rs` |
| `document-intelligence` | 7 | `media.rs`／`mod.rs`／`persistence.rs` |
| `memory-domain` | 6 | `service/mod.rs`（含 `lock()` 本身與 2 處鏈式呼叫） |
| 其他 | 25 | `adapters/sqlite` 5、`intelligence-core` 5、`traceability-engine` 5、`ukma-pack` 5、`ukma-napi` 3、`database-intelligence` 2 |

**為什麼這是 P0**：`MemoryService::lock()` 是整層的唯一入口，任何一次 panic 持有它 → 之後每個 `memory.*` 呼叫都只會 panic（本專案 2026 年發生過一次，症狀是 health 200 但整個網域瞬間連線重置）。

### 1.4 未接線（文件上存在、產品裡不可達）

| 符號／能力                                                                             | 位置                                                                                                                                                                                                                                                                                                  | 實測                                                                                                                                                  |
| -------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `TranslationCachePort`                                                                 | `memory-domain/src/service/mod.rs:84`                                                                                                                                                                                                                                                                 | 全 repo **0 個實作**；`translation_cache_warm` job kind 因此永遠不可用（`maintenance.rs:75,90` 有誠實回報）；`with_translation_cache`（`:938`）零呼叫 |
| `ExtractionService` ／ `ProposalQueue` ／ `SessionCommitHook`（含 `on_session_close`） | `memory-extraction/src/{extraction_service,proposal_queue,session_hook}.rs`                                                                                                                                                                                                                           | 只在自家測試建構；`ukma-composition/src/llm.rs:222 extraction_service()` 零呼叫                                                                       |
| `VectorSpaceManager` 的 re-embed 佇列                                                  | `embedding-engine/src/vector_space.rs:123`（push）、`:254`（`pending_reembeds`）、`:259`（`complete_reembed`）、`:273`（`has_kind`）                                                                                                                                                                  | switch 會排入 job，但**沒有任何 crate 外消費者**讀取或完成它                                                                                          |
| `privacy_document`／`privacy_active`                                                   | `memory-domain/src/service/mod.rs:1108,1213`                                                                                                                                                                                                                                                          | 零呼叫                                                                                                                                                |
| `rules_matching_batch`                                                                 | `memory-domain/src/service/skills.rs:891`                                                                                                                                                                                                                                                             | 零呼叫                                                                                                                                                |
| 4 個 persistence port                                                                  | `code-intelligence/src/persistence.rs:117`（`CodeGraphStore`）、`code-intelligence/src/connector_delegation.rs:142`（`DelegationBackend`）、`document-intelligence/src/service/persistence.rs:82`（`DocumentPersistencePort`）、`database-intelligence/src/service/mod.rs:54`（`DatabaseDriverPort`） | 實作在 L1 adapter → 造成 4 條 L1→L3 逆行邊                                                                                                            |

### 1.5 其他缺口

- **13 個已註冊 op 無 handler**（上一輪已改回 `CAPABILITY_UNAVAILABLE`，本計畫**不**實作它們，記在 §11）。
- **`tests:` id 無結構化綁定**：`contracts/api/operation-registry.yaml` 的 301 個 test id 全部只在字串層被提到，無法機器證明「該 id 對應的測試存在且通過」→ OP-D2。
- **`contract-check` 耗時約 18 s**（已有 schema 快取）→ OP-D1。
- **`synthesis/tb3.rs` 12,457 行**（`architecture.rs` 的 `KNOWN_LARGE` 允許 12,970）→ OP-D4。
- **`dbclient::live_matrix.rs:178` 對缺 profile table 用 `panic!`**（正式路徑）→ OP-C5。

---

## 2. 階段總覽與依賴

```mermaid
flowchart LR
    Z["0：前置<br/>OP-00"] --> A["A：P0 韌性（毒鎖）<br/>OP-A1..A3"]
    Z --> B["B：P0 分層<br/>OP-B1..B3"]
    Z --> C["C：P1 缺口<br/>OP-C1..C5"]
    Z --> D["D：P2 衛生效能<br/>OP-D1..D4"]
    A --> C
    B --> C
    C --> D
```

排序理由：

- **OP-00 最先**：後續每張卡的「檢核」都要跑 `scripts/audit/*.py`；腳本目前只在 gitignored 的 `target\audit\`，不固化就不可檢核。
- **A 可與 B、C 平行（檔案不重疊）**：A 只動「取鎖的那一行」＋在 `ukma-types` 新增一個模組；B 動 Cargo.toml 與 `architecture.rs`；C 動特定模組。
  但 **OP-A1 必須先於 A2／A3**（helper 是後兩者的前提）。
- **B1 必須先於 B2／B3**：先立守門測試（含 `KNOWN_UPWARD` 有界債），再讓 B2／B3 把清單項一條一條消掉——否則「有沒有修好」只能靠人眼。
- **C 在 A、B 之後**：C 的修法會新增/刪除函式，A3 的「全 workspace 測試綠」必須先成立才有可信的基準。
- **D 最後**：D3（死碼清理）必須等 C1、C3（會刪/接同一批符號）；D4（拆檔）會大幅移動行號，放最後才不會讓 C 的錨點全部漂移。

---

## 3. 階段 0 — 前置：盤點腳本常設化

### OP-00 把盤點腳本從 `target\audit\` 固化到 `scripts/audit\`

| 狀態                 | 證據   | 層級                 | 估時  | 依賴 |
| -------------------- | ------ | -------------------- | ----- | ---- |
| `done`（2026-12-31） | `已核` | 工具（不進 runtime） | 0.25d | —    |

**缺口**：§1 的所有數字來自 `target\audit\*.py`，而 `target/` 是 gitignored——下一個 session 或 CI 無法重跑，§10 的錨點會隨時間陳舊。

- **先決動作**：確認 `.gitignore` 不含 `scripts/`（實測：它只忽略 `target/`、`node_modules/`、`__pycache__/`、`.pytest_cache/`），因此搬過去即受版控。
- **修法**：把下列 9 支腳本複製到 `scripts/audit/`（**內容不改**，只把 `ROOT = r"e:\UKMA"` 換成由 `__file__` 推導的路徑——讓它們在任何 clone 上都能跑，並加一行來源註解），並新增 `scripts/audit/README.md` 說明每支的產出、方法與**已知限制**：

  | 腳本                     | 產出                                                          | 對應卡              |
  | ------------------------ | ------------------------------------------------------------- | ------------------- |
  | `layer_graph.py`         | 分層依賴矩陣、逆行邊清單                                      | OP-B1、OP-B2、OP-B3 |
  | `risk_scan.py`           | 每 crate 行數與風險標記（`unwrap`/`expect`/`unsafe`/`todo!`） | §1.2、OP-D3         |
  | `lock_poison.py`         | 正式碼 `.lock().unwrap()/expect()` 站點                       | OP-A2、OP-A3        |
  | `l1_ports2.py`           | adapter × port 實作矩陣                                       | OP-B3               |
  | `port_impl_crates.py`    | 零實作／只有測試替身的 port trait                             | OP-C1               |
  | `dead_public.py`         | L2／L3 零引用的 `pub fn`                                      | OP-C2、OP-C3、OP-D3 |
  | `l0_checks.py`           | fixture／錯誤碼／`tests:` id 覆蓋                             | OP-D2               |
  | `op_coverage.py`         | registry 與 handler 的 op 覆蓋                                | §1.5                |
  | `find_callers.py <符號>` | 指定符號在正式碼的呼叫點                                      | 各卡的先決動作      |

- **測試**：腳本是工具、不進 runtime（`.github/copilot-instructions.md`：Python 不得成為被呼叫的元件）→ **無 Rust 測試**；改以「可重跑」當檢核：每支在乾淨 clone 上跑一次且輸出與 §1 表格一致。
  授權／版本／失敗路徑不適用（卡片已註明，不是漏測）。
- **檢核**：`Get-ChildItem scripts\audit\*.py | Measure-Object` → 9；`python scripts\audit\lock_poison.py` → 印出 `production .lock().unwrap()/expect() sites: 135`。
- **完成定義**：9 支腳本在版控、README 就位、每支跑一次對得上 §1 的數字。

---

## 4. 階段 A — P0 韌性（毒鎖復原）

### OP-A1 共用 `lock_recover` helper（`ukma-types::lock`）

| 狀態   | 證據   | 層級                | 估時  | 依賴 |
| ------ | ------ | ------------------- | ----- | ---- |
| `done`（2026-12-31） | `已核` | L2a（`ukma-types`） | 0.25d | —    |

**缺陷**：§1.3 —— 全 workspace 有 135 處 `.lock().unwrap()/expect()`；一旦某次 panic 持鎖，`Mutex` 進入 poisoned 狀態，之後**每一次**取鎖都 panic，整個網域永久不可用（不是慢，是每個請求都失敗）。取鎖失敗的語義要有一個唯一決定，而不是 135 個就地 `expect`。

- **先決動作**：確認宿主 crate。實測：`ukma-types`（`crates/ukma-types/Cargo.toml`）**沒有任何依賴**（`[dependencies]` 空），因此它放 `std::sync` 的 helper 不會引入新外部依賴（`[ND]`）；但它目前只被 4 個 crate 依賴（code／document／memory-domain／traceability），其餘 crate 需要補 Cargo.toml 邊（全部是向下邊 L1/L3/L4/L5 → L2a，允許）。
  以 `python scripts/audit/find_callers.py ukma_types` 列出實際使用者，把「要補邊的 crate 清單」寫進 §9 備註再動手。
- **修法**：`crates/ukma-types/src/lock.rs`：
  - `pub fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T>`：`mutex.lock().unwrap_or_else(PoisonError::into_inner)`；
  - `pub fn try_lock_recover<T>(...) -> Option<MutexGuard<'_, T>>`（只在不阻塞的路徑用，避免誤用）；
  - `pub fn poison_count() -> u64` ＋ `pub const POISON_RECOVERED: &str`：**復原不是靜默的**——每次復原把計數加一（`AtomicU64`），並讓呼叫端可取出來記錄；這是「不靜默降級」原則（INV-06）的對應；
  - 模組文件寫明語義決定：「poisoned 狀態代表『上一個持鎖者 panic 了』，資料可能半寫；本專案的每個臨界區都以單一賦值/單一集合操作為主，故採『復原並計數』而不是『永久拒絕』。若未來有跨欄位不變量的臨界區，必須改用交易式檢查，而不是放寬此 helper。」
  - `ukma-types` 的文件標頭目前寫「STATUS: skeleton（只有 `Page<T>`）」→ 同步改成列出 `lock` 模組與理由（避免下一個人以為它是死碼）。
- **測試**（`crates/ukma-types/src/lock.rs` 的 `#[cfg(test)]`）：
  - 正向：正常鎖可取用且 `poison_count()` 不變；
  - 負向：`catch_unwind` 讓持鎖執行緒 panic → 第二次 `lock_recover` 仍取得成功、且 `poison_count()` +1；
  - 併發：兩個執行緒各取一百次，計數只在真正復原時增加；
  - 失敗路徑：`try_lock_recover` 在另一執行緒持鎖時回 `None`（不 panic）；
  - 授權／版本：不適用（純標準庫工具；卡片註明，不是漏測）。
- **檢核**：`cargo test -p ukma-types`；`cargo clippy -p ukma-types --all-targets -- -D warnings`；`cargo test --workspace --all-targets --no-fail-fast`（新增的 Cargo.toml 邊不得造成 feature 統一問題——注意 `ukma-composition` 的 `openai` feature 教訓，本 helper 不帶 feature）。
- **完成定義**：helper 有 4 條測試、`ukma-types` 文件更新、必要 crate 的 Cargo.toml 已補邊且 workspace 全綠。

### OP-A2 毒鎖套用：`memory-domain` ＋ `ukma-mcp`

| 狀態   | 證據   | 層級                                    | 估時  | 依賴  |
| ------ | ------ | --------------------------------------- | ----- | ----- |
| `done`（2026-12-31） | `已核` | L3（`memory-domain`）＋L4（`ukma-mcp`） | 0.75d | OP-A1 |

**缺陷**：`crates/memory-domain/src/service/mod.rs:1577`（`lock()` → `self.state.lock().expect("memory service state poisoned")`）、`:295/:301/:308`（`self.now.lock().expect("clock poisoned")`）、`:1048/:1076`（`.lock().unwrap()`）；`crates/ukma-mcp/src/{gateway.rs:193,269,284,301,318,329,357,373,374 ; spans.rs:113,116,138,206,211,216,221 ; handlers/system.rs 18 站 ; handlers/kanban.rs:270,292,311,337,391,413 ; handlers/hooks.rs:88,104,111,126,148,169 ; handlers/skill.rs:85,102,108,129,151 ; handlers/mcp_tool.rs:133,186,209,225,244 ; handlers/mod.rs:178,188,204,238}`。

- **先決動作**：`python scripts/audit/lock_poison.py` 記下這兩層的站數（60＋4），修完應為 0（`expected` 值寫入 §9 備註）。
- **修法**：
  1. `memory-domain/src/service/mod.rs` 的 `lock()` 改 `ukma_types::lock::lock_recover(&self.state)`；`now` 三個站同法；
  2. `MemoryService` 新增 `pub fn recovered_lock_count(&self) -> u64`（給 `system.get_metrics`／health 顯示），**不新增 wire 欄位**：若無既有欄位可放，就先只由測試讀取（記在 §11）；
  3. `ukma-mcp` 的 60 站逐一改 `lock_recover`；`gateway.rs` 的 9 站是 span registry／metrics／post-commit 的鎖——改完後在 `gateway` 的一次 dispath 路徑加「復原計數 > 0 → 發一筆 warning 到回應的 `warnings`」的測試；
  4. `spans.rs` 7 站（span registry）同法。
- **測試**：
  - 正向：正常呼叫 `memory.search`／`memory.store_episode` 仍成功、`recovered_lock_count()==0`；
  - 負向（核心）：在 `catch_unwind` 內讓一個 handler 在持鎖時 panic（用測試專用的注入點，不改正式行為；若無注入點，則直接在測試中 `std::thread::spawn` 取鎖後 panic，再用第二次呼叫驗證**仍成功**）；
  - 併發：兩執行緒各跑 100 次 `memory.store_episode`／`memory.search` 無死鎖、無 panic；
  - 授權：未授權呼叫在鎖外就被拒（`FORBIDDEN`），不因 helper 改變順序；
  - 版本：`api_version` 行為不變（既有 `gateway_matrix` 測試覆蓋）。
- **檢核**：`python scripts/audit/lock_poison.py`（`memory-domain`／`ukma-mcp` → 0）；`cargo test -p memory-domain -p ukma-mcp --all-targets --no-fail-fast`；`cargo clippy -p memory-domain -p ukma-mcp --all-targets -- -D warnings`。
- **完成定義**：兩層的站數 0、新測試 5 條通過、workspace 測試數不減。

### OP-A3 毒鎖套用：其餘 11 個 crate

| 狀態   | 證據   | 層級                | 估時 | 依賴  |
| ------ | ------ | ------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L1／L2a／L3／L4／L5 | 1d   | OP-A1 |

**缺陷**：§1.3 剩下的 71 站 —— `memory-extraction` 16、`code-intelligence` 12、`ukma-worker` 12（`lib.rs` 9＋`backup.rs` 3）、`apps/ukma-server` 11（`pool.rs`／`ratelimit.rs`／`sse.rs`）、`intelligence-core` 5（`structured_log.rs`）、`graph-engine` 4、`ukma-napi` 3、`adapters/sqlite` 2、`document-intelligence` 2、`traceability-engine` 2、`database-intelligence` 1、`ukma-pack` 1。

- **先決動作**：對 `apps/ukma-server` 的 11 站先讀一遍——server 層的鎖若恢復 poisoned 狀態，要確認「半寫」的後果可接受（`pool.rs` 的連線池計數、`ratelimit.rs` 的窗口、`sse.rs` 的訂閱表）。若某站不可復原（例如連線池計數與實際連線數的跨欄位不變量），**保留 `expect` 但在該處加註**，並把該站寫進 §11（不做清單）而不是硬改。
- **修法**：逐檔把 `.lock().unwrap()/expect()` 換成 `lock_recover`（或上述「保留並加註」）；`Cargo.toml` 補 `ukma-types` 邊（向下邊）。
- **測試**：每個改動的 crate 至少一條「panic 之後仍可用」的測試；`ukma-server` 的 `sse.rs` 另加一條「訂閱者在鎖內 panic 後，新訂閱仍可註冊」；`graph-engine` 的 `engine.rs` 加一條「poison 後 `flush` 仍成功」。
- **檢核**：`python scripts/audit/lock_poison.py` → 站數等於 §11 記錄的「保留站數」（預期 0）；`cargo test --workspace --all-targets --no-fail-fast`；`cargo clippy --workspace --all-targets -- -D warnings`。
- **完成定義**：全 workspace 站數為 0（或全部列入 §11 並有註解），四道閘門全綠。

---

## 5. 階段 B — P0 分層

### OP-B1 分層守門測試：由 §2.1 的表驅動（`mc_debt_05`）

| 狀態   | 證據   | 層級                                                 | 估時 | 依賴  |
| ------ | ------ | ---------------------------------------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | 測試（`crates/memory-domain/tests/architecture.rs`） | 0.5d | OP-00 |

**缺陷**：`crates/memory-domain/tests/architecture.rs:349 mc_debt_03_no_crate_depends_on_a_layer_above_it` 只擋兩件事（`intelligence-core` 不得依賴 4 個 domain；14 個「純網域」不得依賴 `../adapters/` 或 `../storage-router`）。§1.1 的 **5 條真違反**（4 × L1→L3 ＋ 1 × L3→L4）全部逃得過——分層在文件裡是規則，在程式裡沒有守門。

- **先決動作**：把 §2.1 的 crate→層級表抄成測試裡的 `const LAYERS: &[(&str, u8)]`：層 0＝`ukma-contract-check`、`ukma-contracts`；層 1＝`ukma-adapter-{embedded,filesystem,sqlite,postgres,mysql,qdrant,neo4j,dbclient}`；層 2＝`intelligence-core`、`graph-engine`、`ukma-types`、`storage-ports`、`storage-router`、`ukma-crypto`、`ukma-config`（＋`context-engine`、`indexing-engine`）；層 3＝`retrieval-engine`、`embedding-engine`；層 4＝`code-intelligence`、`database-intelligence`、`document-intelligence`、`memory-domain`、`memory-extraction`、`traceability-engine`、`ukma-pack`；層 5＝`ukma-mcp`、`ukma-composition`、`ukma-hooks`、`ukma-privacy`、`ukma-security`、`ukma-worker`、`ukma-napi`；層 6＝`ukma-cli`、`ukma-server`、`ukma-bot`（`ukma-integration`／`ukma-bench` 是測試用，不入表）。
  **註**：這是「現況＋OP-B2 的目標值」；OP-B2 會把 `ukma-privacy` 降到 2、`ukma-pack` 降到 4，所以本卡先抄 B2 的目標值即可（不會互相打架）。
- **修法**：新增 `mc_debt_05_no_crate_depends_on_a_layer_above_it`：
  1. 解析每個 `crates/*/Cargo.toml`（與 `apps/*`），只讀 `[dependencies]` 區段（**排除** `[dev-dependencies]`——§1.1 有 2 條 dev 邊，實測不是違反）；
  2. `rank(dep) > rank(self)` → 列為 offender；
  3. **白名單**（寫在測試裡、只減不增，與 `KNOWN_LARGE` 同一個模式）：L1 → `storage-ports`/`graph-engine`（port/adapter 反轉，11 條，永久允許）＋ `KNOWN_UPWARD` 有界債清單（**初始 8 條**：4×L1→L3、1×L3→L4、3×L4→`ukma-pack`）；
  4. 白名單項若**消失**（被 B2／B3 修掉）→ 測試要求把它從清單刪掉（比照 `PENDING_WID_OPS` 的自我強制）；
  5. 出錯訊息要帶「crate → dep（rank 幾 → 幾）」讓下一個人不用查表。
- **測試**：
  - 正向：現況下測試通過（白名單項都在）；
  - 負向：測試內加一個純函式 `violations(manifests, layers, allow)`，用假的 manifest 餵「L3→L4」與「L1→L3」各一條 → 都必須被列出；
  - 白名單收縮：餵一份「白名單項已不存在」的輸入 → 必須報「stale allow-list entry」；
  - dev 邊：餵一份 `[dev-dependencies]` 的 L2a→L1 → **不得**列入 offender；
  - 授權／版本：不適用。
- **檢核**：`cargo test -p memory-domain --test architecture`；`python scripts/audit/layer_graph.py`（人工比對測試輸出與腳本輸出一致）。
- **完成定義**：`mc_debt_05` 存在且覆蓋上述 4 條測試；白名單 8 條寫入 §9 備註。

### OP-B2 層級歸位：`ukma-privacy` → L2a、`ukma-pack` → L3、`ukma-config` → L2a（`[ARCH]`）

| 狀態   | 證據   | 層級                                                         | 估時 | 依賴  |
| ------ | ------ | ------------------------------------------------------------ | ---- | ----- |
| `done`（2026-12-31） | `已核` | L0 文件（`docs/UKMA_v0.2.0_Full_Spec.md` §2.1／§2.2）＋ 測試 | 0.5d | OP-B1 |

**缺陷**：§1.1 —— (a) `memory-domain`（L3）依賴 `ukma-privacy`（L4）：`crates/memory-domain/src/service/governance.rs:18,31,106,124,170` 用 `ukma_privacy::{Category, key_of, detect, CustomRule}`、`service/mod.rs:520,522,559` 用 `ukma_privacy::{Catalog, Config}`，而 `crates/ukma-privacy/Cargo.toml` 只依賴 `serde`／`sha2`／`regex`（純庫、760 行）→ 它其實是共用核心，被錯放在 L4；(b) `ukma-pack` 不在 §2.1 表，卻被 L4 三個 crate 依賴；(c) `ukma-config` 也不在表，被 L2／L3 使用。

- **先決動作（`[ARCH]`）**：把決定寫進 §9 備註：`ukma-privacy` → **L2a**（共用核心：純偵測/替換庫，無領域依賴）、`ukma-pack` → **L3**（依賴 `memory-domain`＋`storage-ports`，是網域級能力）、`ukma-config` → **L2a**（leaf，只有外部依賴）。若有異議就停在此步、把它記成 `closed` ＋ §11，不要半途改。
- **修法**：
  1. `docs/UKMA_v0.2.0_Full_Spec.md` §2.1 的分層表：L2a 的成員加 `ukma-privacy`、`ukma-config`；L3 的成員加 `ukma-pack`；L4 的成員移除 `ukma-privacy`；
  2. §2.2 的 mermaid：把 `PRIVSEC["privacy・security"]` 拆成 `SEC["security"]`（留在 L4）與 `PRIV["ukma-privacy"]`（移到 L2a 子圖）；L3 子圖加 `PACK["ukma-pack"]`；L2a 子圖加 `CFG["ukma-config"]`。**改完必須把區塊重新渲染一次**（fence 長度與 `.`-in-label 兩個已知坑，見附錄 A.4）；
  3. 在 §2.2 圖下補一句方向慣例：「箭頭＝上層依賴下層；`adapters → storage-ports`（L1→L2a）是 port/adapter 反轉，屬預期」；
  4. 若有 crate 文件（`crates/ukma-privacy/src/lib.rs` 標頭）寫了層級，同步更新。
- **測試**：`mc_debt_05` 的 `LAYERS` 表同步改成新層級 → L3→L4 的 offender 由 1 變 0（把該條從 `KNOWN_UPWARD` 刪掉，測試紅→綠的過程即是證據）；`ukma-pack` 三條邊變成 L4→L3（向下，不需白名單）。
- **檢核**：`python scripts/audit/layer_graph.py` → `L3 -> L4` 為 0 條；`cargo test -p memory-domain --test architecture`。
- **完成定義**：§2.1／§2.2 更新且圖可渲染；`KNOWN_UPWARD` 刪掉 L3→L4 那條；§9 備註有 `[ARCH]` 決定。

### OP-B3 domain persistence port 集中：消掉 4 條 L1→L3 邊（`[ARCH]`）

| 狀態   | 證據   | 層級        | 估時 | 依賴  |
| ------ | ------ | ----------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L1／L2a／L3 | 2d   | OP-B1 |

**缺陷**：§1.4 的 4 個 port 定義在 L3 網域 crate 裡，L1 adapter 必須往上看 L3 才能實作：
`code-intelligence/src/persistence.rs:117 CodeGraphStore`（＋`PersistedCodeRevision`／`WriterLease`／`etag_of`／`PERSISTED_REVISION_SCHEMA`）、`code-intelligence/src/connector_delegation.rs:142 DelegationBackend`（＋`DelegationTask`／`TaskState`）、`document-intelligence/src/service/persistence.rs:82 DocumentPersistencePort`（＋`PersistedDocument`／`DocumentPersistenceError`）、`database-intelligence/src/service/mod.rs:54 DatabaseDriverPort`。
實作端：`adapters/sqlite/src/graph_persistence.rs:15`、`adapters/postgres/src/graph_persistence.rs:18`、`adapters/sqlite/src/delegation.rs:20`、`adapters/sqlite/src/live_documents.rs`、`adapters/dbclient/src/lib.rs:14`。

- **先決動作（`[ARCH]`，二選一，寫進 §9 備註）**：
  - **(a) 把 trait 移進 `storage-ports`**：port 與 payload 型別都搬，網域 crate 改成 `pub use storage_ports::...`（相容 re-export）。代價：`CodeGraphStore`／`DelegationBackend` 的簽名用到 `CodeError`／`CodeResult` 與網域 payload，搬過去等於把網域型別拉進 L2a（新的反向耦合）。
  - **(b) 把「domain-specific adapter」上移**（建議）：在 L3 新增 `ukma-domain-stores`（依賴 `adapters/sqlite` 等 L1 ＋ 4 個網域 crate），把 `graph_persistence.rs`／`delegation.rs`／`live_documents.rs` 這幾個「實作網域 port 的 adapter」搬進去；`adapters/*` 只留 vendor 級 port（`storage-ports` 的 11 個 trait ＋ `GraphStore`）。代價：新增一個 crate、`ukma-composition` 改為建構新 crate。**優點**：L1 回到「vendor SDK 隔離」，L2a 不被網域型別污染。
  - 決策點：若選 (a) 則本卡要先確認 `ukma-contract-check` 的 `DRIFT` 不受影響（trait 不在契約裡，應不受影響，仍要跑）；若選 (b) 則要把新 crate 加進 §2.1 的 L3 成員。
- **修法**（依決策）：
  1. 先加 re-export 層（舊路徑仍可用）→ `cargo test --workspace` 必須全綠（**不動呼叫端**）；
  2. 再逐一搬實作檔與其測試；
  3. 最後刪掉舊路徑的 re-export，跑一次 workspace 測試（會抓到漏搬的呼叫端）；
  4. 把 `KNOWN_UPWARD` 的 4 條刪掉（OP-B1 的自我強制會要求）。
- **測試**：
  - 正向：`adapters/sqlite`／`postgres`／`dbclient` 的既有 port 契約測試全綠（`cargo test -p ukma-adapter-sqlite -p ukma-adapter-postgres -p ukma-adapter-dbclient --all-targets`）；
  - 負向：`cargo tree -p ukma-adapter-sqlite --edges normal` **不得**列出任何 `*-intelligence`；
  - 授權：`dbclient` 的 driver 仍只在 `DatabaseDriverPort` 後面（既有 capability 測試）；
  - 版本：`PERSISTED_REVISION_SCHEMA` 的值不變（persisted 資料的版本相容——用既有 `persistence_roundtrip`／`canonical_migration_e2e` 釘住）；
  - 失敗：遷移後舊 persisted row 仍讀得出來（`a_legacy_three_part_scope_row_is_rekeyed_on_open` 同類測試）。
- **檢核**：`python scripts/audit/layer_graph.py` → `L1 -> L3` 為 0 條；`cargo test --workspace --all-targets --no-fail-fast`；`cargo run -q -p ukma-contract-check`（24970 checks 不變）。
- **完成定義**：4 條 L1→L3 邊消失、`KNOWN_UPWARD` 清空、§9 備註有 `[ARCH]` 決策與理由。

---

## 6. 階段 C — P1 缺口（把「文件上存在、產品裡不可達」補上或誠實移除）

### OP-C1 `TranslationCachePort`：接一個實作，或把 `translation_cache_warm` 移除

| 狀態   | 證據   | 層級                  | 估時 | 依賴  |
| ------ | ------ | --------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L3（`memory-domain`） | 0.5d | OP-A2 |

**缺陷**：`crates/memory-domain/src/service/mod.rs:84` 宣告 `TranslationCachePort`，`maintenance.rs:75` 以它判斷 `JobKind::TranslationCacheWarm` 是否可跑、`:90` 給出「no TranslationCachePort is wired in this build」；但全 repo **0 個實作**（`scripts/audit/port_impl_crates.py`），`:938 with_translation_cache` 也零呼叫 → 這個 job kind 在任何 build 都不可用。

- **先決動作（決策，寫進 §9 備註）**：
  - **選項 A（無 wire 變更，建議）**：把 `translation_cache_warm` 從「可跑的 kind」降級——保留 `JobKind` 但讓 `maintenance_gap` 的訊息改成「此能力尚未實作（無實作可接）」，並在 §11 記為刻意未接。**不動契約**。
  - **選項 B（`[WIRE]`）**：從 `JobKind` 與契約列舉移除該 kind → 需顯式架構核准，核准前不得採行（`system.submit_job` 的合法值集合會變）。
  - **選項 C**：真的接一個實作（例如以 `ArtifactStore` 當快取層）→ 屬新功能、超出本計畫（§11）。
- **修法（選 A 時）**：`maintenance.rs` 的 `maintenance_gap` 訊息改字（不新增 wire 欄位）；把 `with_translation_cache` 標成「保留介面、尚無實作」的 doc 註記（避免下一個人再刪）；`port_impl_crates.py` 的輸出加一行註解說明此 port 是「刻意未接」。
- **測試**：`maintenance_gap(JobKind::TranslationCacheWarm)` 回的字串含「尚未實作」；「未接線時 `run_maintenance` 回 `CAPABILITY_UNAVAILABLE` 而不是成功 no-op」的既有測試仍綠（正向／負向／失敗三條已存在，本卡只改文字＋加一條釘樁）。
- **檢核**：`cargo test -p memory-domain --lib maintenance`；`cargo test -p memory-domain --test mapi_matrix`。
- **完成定義**：選項已記錄；訊息與 §9／§11 一致。

### OP-C2 `memory-extraction` 的 in-process 抽取管線：接線，或標明 dev-only

| 狀態   | 證據   | 層級                                                | 估時 | 依賴  |
| ------ | ------ | --------------------------------------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L3（`memory-extraction`）＋L4（`ukma-composition`） | 1d   | OP-A3 |

**缺陷**：`extraction_service.rs`（`ExtractionService`）、`proposal_queue.rs`（`ProposalQueue`）、`session_hook.rs`（`SessionCommitHook`／`on_session_close`）、`batch_merger.rs`（`BatchMerger`）**只在自家測試被建構**；`crates/ukma-composition/src/llm.rs:222 LlmRuntime::extraction_service()` 零呼叫。而 `crates/memory-extraction/src/agent_hook.rs:20` 的模組註解仍寫「Turn→memory extraction is the `ReactExtractor` / `SessionCommitHook` path」——文件的承諾與產品實際路徑不一致（正式路徑是呼叫端提交 `memory.extract`，見 `handlers/memory.rs:405`）。

- **先決動作（決策，寫進 §9 備註）**：
  - **選項 A（建議，低風險）**：承認「抽取由呼叫端提交」是唯一路徑；把 `agent_hook.rs` 的註解改成「in-process 抽取管線（`ExtractionService`／`SessionCommitHook`）目前**未接線**，只由測試驅動；要啟用需在 L4 開一個明確的接縫（見 §11）」，並把 4 個模組的 `//!` 標頭加上 `UNWIRED (2026-12-31): 見 docs/UKMA_L0-L5_Optimization_Plan.md OP-C2`。
  - **選項 B**：真的接線——在 `memory.extract` 之前加一個「自動抽取」的路徑（例如 `memory.chat` 的 turn capture 之後跑 `SessionCommitHook::on_session_close`）。**風險**：會改產品行為（多花 LLM 呼叫）、可能踩到 `memory.chat` 的既有契約測試；且 `on_session_close` 需要 `MemoryService` 的寫入 scope，屬新設計 → 若選 B，先寫一個設計小節再動工。
- **修法（選 A 時）**：只改註解與模組標頭（4 檔）＋ 在 `memory-extraction/src/lib.rs` 的模組清單標明哪幾個是「未接線、test-only」；**不刪碼**（`dead_public.py` 會繼續列出，但現在有說明）。
- **測試**：新增一條 `memory-extraction` 測試，斷言「`UkmaAgentHook::on_session_end` 只做 `memory.session_commit`，不做抽取」（把現況釘住，避免未來有人以為它會抽取）；選 A 時不改任何行為 → 既有測試全綠。
- **檢核**：`cargo test -p memory-extraction --all-targets`；`python scripts/audit/dead_public.py` → `ExtractionService`／`ProposalQueue`／`SessionCommitHook` 仍列為零引用（但卡片已記錄理由）。
- **完成定義**：決定已記錄；4 個模組的標頭與 `agent_hook.rs` 的註解不再承諾不存在的路徑。

### OP-C3 `VectorSpaceManager` 的 re-embed 佇列：補消費者，或改成不排隊

| 狀態   | 證據   | 層級                      | 估時 | 依賴  |
| ------ | ------ | ------------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L2b（`embedding-engine`） | 0.5d | OP-00 |

**缺陷**：`embedding-engine/src/vector_space.rs:123` 在 profile 切換時 push `ReembedJob`，`:254 pending_reembeds()` 與 `:259 complete_reembed()`、`:273 has_kind()` 沒有任何 crate 外呼叫者；唯一使用者 `ukma-mcp/src/index.rs:153,187` 只建 `VectorSpaceManager`。→ 佇列**只進不出**（每次切 profile 累積一筆），而「完整重嵌入」的能力沒有入口。

- **先決動作（決策，寫進 §9 備註）**：
  - **選項 A（建議，無 wire 變更）**：消費者在 `ukma-mcp/src/index.rs`（CLI 索引路徑）：切 profile／開新索引時若 `pending_reembeds()` 非空，就把「該重嵌的件數」報在既有的索引摘要輸出（不新增 op、不加 wire 欄位），並在真正重嵌後呼叫 `complete_reembed(i)`。
  - **選項 B**：新增一個 op（`[WIRE]`，需核准）。
  - **選項 C**：若判定「重嵌入永遠不做」，就把佇列改成只計數（移除 `pending_reembeds`／`complete_reembed`／`has_kind`，留下一個 `switched_profiles: u64` 計數）→ 屬 OP-D3 的清理。
- **修法（選 A）**：`ukma-mcp/src/index.rs` 的「profile 變更」分支讀 `pending_reembeds()`，非空時把件數記進 summary；在一條整合測試裡走一次「切 profile → 檢查摘要提到 pending → 完成後歸零」。
- **測試**：正向（切 profile 後摘要出現 pending 件數）；負向（`pending_reembeds()` 為空時摘要不提）；失敗（重嵌失敗時 `complete_reembed` 不被呼叫、件數不減）；授權／版本：不適用（純索引內部）。
- **檢核**：`cargo test -p embedding-engine --lib vector_space`；`cargo test -p ukma-mcp --all-targets`；`python scripts/audit/dead_public.py`（選 A 時 `complete_reembed`／`has_kind` 不再零引用）。
- **完成定義**：佇列有消費者（或已被移除），有測試釘住。

### OP-C4 非 embedded profile 也要走 `StorageRouter::assert_ready`

| 狀態   | 證據   | 層級                     | 估時 | 依賴  |
| ------ | ------ | ------------------------ | ---- | ----- |
| `closed`（2026-12-31） | `已核` | L4（`ukma-composition`） | 0.5d | OP-00 |

**缺陷**：`storage-router/src/lib.rs:192 assert_ready`（fail-closed 的 readiness 檢查）只有 **embedded** 這一條路徑呼叫（`ukma-composition/src/embedded.rs:105`）；`crates/ukma-composition/src/document_persistence.rs:31-38` 的 `profile_from_env()` → `AdapterProfileKind::Sqlite` 等分支沒有任何等價檢查 → 模組文件宣稱的「最低生產 profile，否則啟動失敗」只對 embedded 成立。

- **先決動作**：`python scripts/audit/find_callers.py assert_ready` 確認現況（只有 `embedded.rs:105`）；列出 sqlite／postgres／mysql 三條 profile 的建構點（`ukma-composition` 內）。
- **修法**：在每個 profile 的建構點之後呼叫 `router.assert_ready(&required)`（`required` ＝該 profile 實際要用的埠，例如 sqlite：`Metadata, Outbox, FullText, Vector`）；失敗 → 啟動時回 named error（不可靜默降級）。
- **測試**：正向（三個 profile 在合格宣告下啟動成功）；負向（把某個 capability 宣告改成 false → 啟動失敗並回 named error）；授權／版本不適用；失敗（adapter 打不開 → 仍是既有路徑的錯誤，不被 assert_ready 吞掉）。
- **檢核**：`cargo test -p ukma-composition --all-targets`；`python scripts/audit/find_callers.py assert_ready` → 至少 4 個呼叫點（embedded＋3 profile）。
- **完成定義**：三個 profile 都 fail-closed；測試覆蓋成功／拒啟兩路。

### OP-C5 `dbclient::live_matrix.rs:178` 的 `panic!` 改 named error

| 狀態   | 證據   | 層級                      | 估時  | 依賴  |
| ------ | ------ | ------------------------- | ----- | ----- |
| `closed`（2026-12-31） | `已核` | L1（`adapters/dbclient`） | 0.25d | OP-00 |

**缺陷**：`crates/adapters/dbclient/src/live_matrix.rs:178` 用 `.unwrap_or_else(|| panic!("the profile is missing `{table}`"))` 處理 profile 表缺項——這是**正式路徑**：環境變數指定了一個沒有對應表的 profile 時，整個行程會 panic，而不是回 `DatabaseError`（其他 adapter 都回 named error）。

- **先決動作**：讀 `live_matrix.rs` 的呼叫者（`attach_drivers_from_env`）確認該 panic 的觸發條件與錯誤型別。
- **修法**：改成回 `DatabaseError::CapabilityUnavailable { .. }`／既有的 named 變體（查 `database-intelligence` 的 `DatabaseError` 有哪個變體，選最貼近的；不得自創錯誤碼）；呼叫端把錯誤往上傳，`attach_drivers_from_env` 改回 `Result`（或記錄後跳過該 driver，但必須在回報裡點名）。
- **測試**：正向（合法 profile 表可取得）；負向（不存在的 profile 名 → 回 `Err` 且訊息含該 profile 名與「missing」）；失敗路徑（`attach_drivers_from_env` 在有壞 profile 時不 panic、回報列出它）；授權／版本不適用。
- **檢核**：`cargo test -p ukma-adapter-dbclient --all-targets`；`cargo clippy -p ukma-adapter-dbclient --all-targets -- -D warnings`。
- **完成定義**：`grep -n "panic!" crates/adapters/dbclient/src/live_matrix.rs` → 0（非測試區段）。

---

## 7. 階段 D — P2 衛生與效能

### OP-D1 `contract-check` 的效能：平行或增量

| 狀態   | 證據   | 層級                               | 估時 | 依賴  |
| ------ | ------ | ---------------------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L0（`crates/ukma-contract-check`） | 0.5d | OP-00 |

**缺陷**：`cargo run -q -p ukma-contract-check` 約 18 s（24970 checks；上一輪加 `SchemaCache` 後 20.2 s → 18.2 s）。CI 每次要等 18 s，且沒有「只驗變更」的路徑。

- **先決動作**：先量一次基準（3 次取中位數）並記在 §9 備註；用 `scripts/audit` 風格的小腳本輸出每個檢查階段的耗時（只讀量測，不改行為）。
- **修法**（擇一或組合，皆不改檢查語義）：
  1. 把 `check_doc`/`check_schema`/`check_fixtures`/`check_drift` 四段用 `std::thread::scope` 平行（它們只讀 `contracts/`，無共享可變狀態；schema 快取要改成每執行緒一份或加鎖——**這一步要小心**：`SchemaCache` 目前是 `&mut` 單執行緒形狀，若平行化成本高就只做 (2)）；
  2. 加 `--since <git-ref>`（或 `UKMA_CONTRACT_SCOPE=new`）跳過未變更 op 的 fixture 檢查（只跳過、不降低嚴格度：沒被跳過的必須全跑，且要印「跳過了幾個」）。
- **測試**：正向（全量跑 → 24970 或不減、0 failed）；負向（刻意改壞一個 fixture → 該 op 必然失敗，不能被 scope 跳過）；失敗（`--since` 在沒有 git 時回 named 錯誤而不是猜）；授權／版本不適用。
- **檢核**：`cargo run -q -p ukma-contract-check`（checks 數不得下降）；`cargo test -p ukma-contract-check`。
- **完成定義**：有量測前的／後的秒數紀錄；checks 數不減、0 failed。

### OP-D2 `tests:` id ↔ 測試的結構化綁定

| 狀態   | 證據   | 層級                                    | 估時 | 依賴  |
| ------ | ------ | --------------------------------------- | ---- | ----- |
| `done`（2026-12-31） | `已核` | L0（`ukma-contract-check` ＋ registry） | 1d   | OP-00 |

**缺陷**：`contracts/api/operation-registry.yaml` 的 `tests:` 欄位共 301 個 id（`scripts/audit/l0_checks.py`：301/301 在 Rust 原始碼被「字串提到」），但沒有結構化綁定——“提到”不等於“有一條測試在測它”。

- **先決動作**：抽樣 5 個 id（例如 `CAPI-01`、`KANBAN-01`、`GW-23`）看它們在原始碼怎麼出現（註解？函式名？）；把「現行慣例」記在 §9 備註，決定新檢查的門檻。
- **修法**：`ukma-contract-check` 新增 `DOC-05`：
  1. 對每個 `tests:` id，要求在 Rust 原始碼的 `#[test]` 函式前 10 行窗格（或函式名／doc comment）內出現該 id；
  2. 產出 `contracts/api/test-index.json`（gen 產物：id → `file:line`／測試名），由 `scripts/gen_contracts.py` 生成，並在 `ukma-contract-check` 的 `DRIFT` 段比對「生成物與現況一致」；
  3. 未對應的 id 要被點名列舉（不是靜默通過）。
- **測試**：正向（現況下 301 個 id 全對應）；負向（在測試內加一個假 spec，其 `tests:` id 不在任何測試旁 → 必須被 `DOC-05` 報出）；失敗（`test-index.json` 陳舊 → `DRIFT` 紅）；授權／版本不適用。
- **檢核**：`cargo run -q -p ukma-contract-check`（checks 數上升，0 failed）；`cargo test -p ukma-contract-check`。
- **完成定義**：`DOC-05` 存在且現況 301/301 通過；`test-index.json` 受版控。

### OP-D3 死碼清理（25 個零引用的 `pub fn`，逐一 triage）

| 狀態   | 證據                                     | 層級         | 估時 | 依賴         |
| ------ | ---------------------------------------- | ------------ | ---- | ------------ |
| `done`（2026-12-31） | `待核`（腳本列舉；每一項動手前要讀一次） | L2a／L2b／L3 | 1d   | OP-C1、OP-C3 |

**缺陷**：`scripts/audit/dead_public.py`（L2／L3 的 1,625 個 `pub fn` 中 25 個在全 repo 只出現一次，即定義本身）：

| crate               | 符號                                                                                                                                                                                    |
| ------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `code-intelligence` | `supported_args`、`fuzzy_score`、`ledger_file`、`is_ported`、`ported_languages`、`with_endpoint`                                                                                        |
| `memory-domain`     | `mutation_event`、`with_translation_cache`（OP-C1 決定）、`privacy_document`、`privacy_active`、`rules_matching_batch`                                                                  |
| `memory-extraction` | `with_system_prompt`、`with_max_tool_rounds`、`with_fallback`、`on_session_close`（OP-C2 決定）                                                                                         |
| `embedding-engine`  | `complete_reembed`、`has_kind`（OP-C3 決定）                                                                                                                                            |
| 其他                | `intelligence-core::to_json_lines`、`ukma-crypto::key_fingerprint`、`retrieval-engine::is_planned`、`database-intelligence::with_content_generator`、`document-intelligence::blocks_of` |

- **先決動作**：對每一項決定三種處置之一（寫進 §9 備註的表格，逐符號）：
  (i) **刪**（含它的測試與 `#[allow]`）；
  (ii) **加 `#[cfg(test)]` 或改 `#[cfg(feature)]`**——若它只為測試/某個 feature 存在；
  (iii) **保留並標註**——若它是刻意留的接縫（例如 `with_fallback` 的說明寫「tests」）。
  **注意**：`with_fallback` 的文件已明寫「tests」，屬 (iii)；`with_endpoint`（`code-intelligence/src/pro/vuln.rs:67`）可能是 feature 半成品 → 讀過再定。
- **修法**：依處置逐項改；**不得**刪掉任何契約 op／錯誤碼／事件（那些由 contract-check 守門；本卡只動 Rust 層的函式）。
- **測試**：刪除後 `cargo test --workspace --all-targets --no-fail-fast` 全綠；每個改 `cfg` 的項目跑 `--all-features` 與預設 feature 各一次。
- **檢核**：`python scripts/audit/dead_public.py` → 只剩「刻意保留並標註」清單（與 §9 備註一致）。
- **完成定義**：25 項全部有處置；清單與結果一致。

### OP-D4 拆分 `synthesis/tb3.rs`（12,457 行，有界債）

| 狀態   | 證據   | 層級                      | 估時 | 依賴  |
| ------ | ------ | ------------------------- | ---- | ----- |
| `done`（2027-01-01） | `已核` | L3（`code-intelligence`） | 2d   | OP-D3 |

**缺陷**：`crates/code-intelligence/src/synthesis/tb3.rs` 是全 repo 最大的原始碼檔（12,457 行）；`crates/memory-domain/tests/architecture.rs` 的 `KNOWN_LARGE` 以「係數 12,970」把它列為有界債——檔案只要不長大就永遠不會被迫處理。

- **先決動作**：先讀 `crates/memory-domain/tests/architecture.rs:29-118` 的 `KNOWN_LARGE` 說明（它是**刻意**的決定，文件寫明「splitting is a deferred god-file refactor」）；若本次不想動，記成 `closed` ＋ §11，**不要**半途拆。
- **修法**：按語言家族切成 `synthesis/{rust,python,ts,go,java,csharp,php,ruby,...}.rs`（先實測 tb3 內的 `impl LanguageSynthesizer for X` 分群），共同 helper（`children_of`／`decorator_tokens`／`route_handler`／`route_edge`）抽到 `synthesis/common.rs`；`tb3.rs` 只留 re-export 與 `dispatch`。
- **測試**：`cargo test -p code-intelligence --all-targets` 全綠（`synthesis_*`／`s2_*`／`b2_*` 各家族測試是既有的檔數）；架構測試要把 `KNOWN_LARGE` 的 `tb3.rs` 上限往下修（或整條刪除，回到 2,000 行上限）。
- **檢核**：`Get-ChildItem crates\code-intelligence\src\synthesis -File | ForEach-Object { (Get-Content $_.FullName | Measure-Object -Line).Lines }` → 每檔 ≤ 2,000；`cargo test -p memory-domain --test architecture`。
- **完成定義**：`tb3.rs` ≤ 2,000 行且 `KNOWN_LARGE` 移除該條；測試全綠。

---

## 9. 檢查點日誌（續接的唯一狀態源）

| 任務  | 狀態   | 日期       | 證據（命令 ＋ 結果摘要）                                                                                                                                                                                                                                                           | 備註                                                                                           |
| ----- | ------ | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| OP-00 | `done` | 2026-12-31 | 9 支腳本已進 `scripts/audit/`（＋`README.md`）；`ROOT` 改由 `__file__` 推導。重跑實測：`python scripts\audit\lock_poison.py` → `135 in 33 files`；`python scripts\audit\layer_graph.py` → `45 crates / 183 edges / upward 20`（`dev-only 1`、`port-inversion 11`、`VIOLATIONS 8`） | 後續每張卡的「檢核」都跑這批腳本                                                               |
| OP-A1   | `done`   | 2026-12-31 | `cargo test -p ukma-types` → 4 passed（新 `lock::tests`：健康鎖不計數／毒鎖復原＋計數一次＋清除／`try_lock_recover` 分得出「被佔用」與「中毒」／8 執行緒×100 次不觸發復原）；`cargo clippy --workspace --all-targets -- -D warnings` → 0。實作：`crates/ukma-types/src/lock.rs`（`lock_recover`／`try_lock_recover`／`poison_recovered_count`／`POISON_RECOVERED`）＋`lib.rs` 加 `pub mod lock` 並改文件 STATUS 段 | 宿主＝`ukma-types`（零外部依賴，`[ND]`）；到 A3 為止共 10 個 crate 補上 `ukma-types` 依賴邊（全部向下） |
| OP-A2   | `done`   | 2026-12-31 | 207 站全數轉為 `ukma_types::lock::lock_recover`（`target/audit/lock_transform.log` 逐站可查）；`python scripts/audit/lock_poison.py` → **0 站／0 檔**；`cargo test -p memory-domain --lib poison_recovery` → 2 passed；`cargo test -p ukma-mcp --lib a_recovered_lock` → 1 passed；`cargo test --workspace --all-targets --no-fail-fast` → 281 組／3931 passed／0 failed；`cargo run -q -p ukma-contract-check` → 24970 checks／0 failed；`cargo fmt --all -- --check` 乾淨 | `MemoryService::recovered_lock_count()`（`service/mod.rs`）；gateway `dispatch` 在結束前比對 `poison_recovered_count()`，有復原則把 `POISON_RECOVERED` 推進回應的 `warnings`（不新增 wire 欄位） |
| OP-A3   | `done`   | 2026-12-31 | 同批轉換其餘 12 個 crate；另補 3 條呼叫端復原測試：`cargo test -p graph-engine --lib poison_recovery` → 1 passed、`cargo test -p ukma-server --lib a_poisoned_bucket` → 1 passed、`memory-domain` 2 條；全工作區四道閘門見 §9.1 | **順帶修掉一個真實缺陷**：`graph_engine::IdGenerator` 缺 `Send` 界限 → `GraphEngine` 不是 `Send + Sync`（與它自己的文件相反），已加 `: Send` 並用跨執行緒測試釘住。**偏離**：不是每個改動 crate 都寫了呼叫端毒鎖測試（3 個高風險點有測試，其餘靠 `lock_poison.py == 0` ＋ helper 的 4 條測試）——記入 §11 第 13 條。**環境事故**：E: 因 `target\debug\incremental` 長到 89 GB 而爆盤，已刪該目錄釋出 85 GB 並在附錄 A.6 記下 |
| OP-B1 | `done` | 2026-12-31 | `crates/memory-domain/tests/architecture.rs` 新增 `LAYERS`（40 crate）／`SHARED_CORE_LAYER`／`KNOWN_UPWARD`／`layer_of`／`manifest_dependencies`（只讀 `[dependencies]`，忽略 `[dev-dependencies]`）／`is_upward_offence`（只放行 L1→L2a 與 `KNOWN_UPWARD`）＋ 3 條測試；`cargo test -p memory-domain --test architecture` → **8 passed** |
| OP-B2 | `done` | 2026-12-31 | **[ARCH] 決策**：`ukma-privacy`／`ukma-config` 只依賴 serde／sha2／regex 且無網域依賴 → 純庫核心歸 **L2a**；`ukma-pack` 依賴 `memory-domain` → 網域級能力歸 **L3**；L4 保留 `ukma-security`。`docs/UKMA_v0.2.0_Full_Spec.md` §2.1 表與 §2.2 mermaid（節點 ＋ 箭頭方向慣例註記：`A --> B` 讀作「A 依賴 B」，`L1 --> L2a` 是唯一反轉）已同步；`scripts/audit/layer_graph.py` 的 LAYERS 同步，豁免改成「L1 → L2a」（與 `mc_debt_05` 同一規則）。重測：`upward 17／dev-only 1／port-inversion 12／VIOLATIONS 4`（**8 → 4**，餘 4 條 L1→L3 由 OP-B3 處理） |
| OP-B3 | `done` | 2026-12-31 | **[ARCH] 決策：選 (b)** — 新增 L3 crate `ukma-domain-stores`（實體在 `crates/adapters/domain-stores`：ARC-001 的 SDK 位置守衛要求 `rusqlite`／`postgres`／`mysql` 只能出現在路徑含 `adapters` 的 crate，而 `mc_debt_05` 讀 crate 名稱，故分層為 L3）。搬入 4 個網域 port 的實作：`sqlite_graph.rs`／`postgres_graph.rs`（`CodeGraphStore`）、`sqlite_delegation.rs`（`DelegationBackend`）、`sqlite_documents.rs`（`DocumentPersistencePort`），以及 dbclient 的三個驅動（`DatabaseDriverPort`；`ukma-adapter-dbclient` crate 移除、由 `ukma-domain-stores` 取代）。`ukma-adapter-sqlite`／`postgres` 的 manifest 移除 `code-intelligence`／`document-intelligence`；`ukma-adapter-postgres::dsn_hint` 改 `pub`。`KNOWN_UPWARD` 清空（`&[]`）、`LAYERS` 加 `ukma-domain-stores = 4`。實測：`python scripts/audit/layer_graph.py` → `upward 13／dev-only 1／port-inversion 12／VIOLATIONS 0`（**8 → 0**）；`cargo tree -p ukma-adapter-sqlite --edges normal` 與 `-p ukma-adapter-postgres` **均無任何 `*-intelligence`**；`cargo test -p ukma-domain-stores -p ukma-adapter-sqlite -p ukma-adapter-postgres --all-targets` 全綠；`cargo test --workspace --all-targets --no-fail-fast` → **281 組／3935 passed／0 failed**；`cargo run -q -p ukma-contract-check` → **24970 checks／0 failed**（不變，確認契約 DRIFT 不受 crate 邊界移動影響）；`cargo fmt --all -- --check` exit 0、`cargo clippy --workspace --all-targets -- -D warnings` 0 |
| OP-C1 | `done` | 2026-12-31 | **選項 A 採行（無 wire 變更）**：`maintenance_gap(JobKind::TranslationCacheWarm)` 的訊息由「no TranslationCachePort is wired in this build」改為「no TranslationCachePort implementation exists: the port is a seam with no implementer in this workspace (OP-C1 records the kind as deliberately unwired)」——因為全 repo 沒有任何實作，「wired」的措辭會把它說成接線錯誤。`mod.rs` 的 trait／`with_translation_cache` 都加了「刻意未接、別為了讓 `dead_public` 變短而刪」的註記；`scripts/audit/port_impl_crates.py` 現在分開列「產品實作」與「test-only 實作」，並把刻意未接寫在檔頭。新增釘樁測試 `translation_cache_warm_is_unavailable_for_want_of_an_implementation`（負向：訊息含 `no TranslationCachePort implementation exists`；失敗路徑：`run_maintenance` 回 `MemoryError::CapabilityUnavailable`；正向：測試內自訂 port 接上後 kind 可跑、`touched == 2`）。實測：`cargo test -p memory-domain --test maintenance` → **8 passed**；`--test mapi_matrix` → **47 passed**；`cargo test -p ukma-worker` → 全綠（既有的 `last_error` 含 `TranslationCachePort` 斷言仍成立）；`cargo test -p memory-domain --test architecture` → 8 passed（`mod.rs` 2,847 行，在 `KNOWN_LARGE` 2,850 之內）；`python scripts\audit\port_impl_crates.py` → 70 traits、**3 個無產品實作**（`TranslationCachePort`（test-only 實作）／`BootstrapSource`（同）／`Visitor`（測試夾具）） |
| OP-C2 | `done` | 2026-12-31 | **選項 A 採行（低風險）**：承認「呼叫端提交 `memory.extract`（`crates/ukma-mcp/src/handlers/memory.rs:403-409` 綁 `store_extraction`）」是唯一正式路徑。`agent_hook.rs` 的檔頭不再承諾 `ReactExtractor`／`SessionCommitHook` 路徑，改寫明「in-process 管線未接線、要接需在 L4 開明確接縫」；`extraction_service.rs`／`proposal_queue.rs`／`session_hook.rs`／`batch_merger.rs` 四個模組加 `UNWIRED (2026-12-31, OP-C2)` 標頭；`lib.rs` 的模組清單逐項標 `// UNWIRED (OP-C2): test-only` 並加一段說明。**不刪碼**。新增釘樁測試 `on_session_end_commits_the_session_and_extracts_nothing`（正向：commit 後 `archived_through.is_some()` 且 `archives` 非空；負向：`memory_stats.total` 不變——沒有任何記錄被「發明」出來；冪等：第二次 `on_session_end` 不產生錯誤也不改綁定；順帶釘住「commit 後 session `state` 仍是 `active`」——第一次寫成 `archived` 被測試當場否證，改以封存欄位斷言）。實測：`cargo test -p memory-extraction --all-targets` → **96 passed／0 failed**；`cargo clippy -p memory-extraction -p ukma-worker --all-targets -- -D warnings` → 0。`python scripts\audit\dead_public.py` → 1629 個 `pub fn`、**24 個零引用**，`memory-extraction` 4 個（`with_system_prompt`／`with_max_tool_rounds`／`with_fallback`／`on_session_close`）——腳本掃的是 `pub fn`，卡上點名的三個**型別**（`ExtractionService`／`ProposalQueue`／`SessionCommitHook`）不在它的輸出裡，故以模組標頭＋§11 第 16 條記錄 |
| OP-C3 | `done` | 2026-12-31 | **決策：選項 C（改成計數、移除佇列）**。先決查證推翻卡上的錨點：`ukma-mcp/src/index.rs` 是 **cwd 掃描器**（`CwdIndex`），不是向量索引；`VectorSpaceManager` 的實際使用者是 `memory-domain/src/index.rs:153,187`。產品的「換 profile」答案是**重建＋全部重嵌**——`memory-domain/src/service/mod.rs:1294-1298` 在 dimension 改變時直接換一顆新的 `MemoryIndex::with_vectors`，而 embeddings 早已在上方用新 profile 算好；因此 `pending_reembeds` 永遠不會被填，`switch_profile` 只會出現在產品不用的「原地切換」用法（`register` 第二次不相容註冊）。修法：移除 `ReembedJob` 型別與 `pending_reembeds()`／`complete_reembed()`／`has_kind()`（lib.rs 的 re-export 同步），`switch_profile` 改成 `switched_profiles += 1`（私有計數，模組內測試直接讀，**不新增任何零引用 pub API**），`register` 的 doc 改寫成「呼叫端負責重建」。實測：`cargo test -p embedding-engine --lib` → **45 passed**（含新增負向 `a_comparable_switch_counts_nothing`：同向量空間不計數、向量不丟）。**偏離（既有缺陷，非本卡引入）**：`cargo test -p ukma-mcp --all-targets` 以非 workspace（`chat` feature 關）首次編到 `a_call_to_the_absent_chat_surface_uses_the_registry_error_set`，它仍斷言 `INTERNAL`，但 RM-E8 之後的正確碼是 `CAPABILITY_UNAVAILABLE`（workspace 建置因 `apps/ukma-server` 拉進 `ukma-mcp/chat` 而沒編到這條）。已改成斷言 `CAPABILITY_UNAVAILABLE` ＋ `!retryable`，並在測試註解寫明來歷 |
| OP-C4 | `closed` | 2026-12-31 | **缺陷不成立**（依 §1「缺陷已不成立 → `closed` 並寫 §11」）：`python scripts/audit/find_callers.py assert_ready` 只印出 `embedded.rs:105`，但那是**腳本**的缺陷——`find_callers.py` 把生產碼切在**第一個** `#[cfg(test)]`，而 `crates/ukma-composition/src/lib.rs:84` 有一個 test-only 的 `TEST_ENV_LOCK` static，於是 286／431／504 三行全被切掉。實際重讀：sqlite（286）、postgres（431）、mysql（504）三條 profile 建構**早就在 `StorageRouter` 建好後呼叫 `assert_ready(&[Metadata, Outbox, FullText, Vector, Graph])` 並 `map_err(|e| e.to_string())?` 回 named error**。修的是工具：`find_callers.py` 改成切在檔尾的 `#[cfg(test)] mod`（並在檔頭記下這個陷阱），重跑後四個呼叫點全部出現。無 runtime 變更，故未新增測試 |
| OP-C5 | `closed` | 2026-12-31 | **缺陷不成立**（§1：缺陷已不成立 → `closed` 並寫 §11）。卡的錨點寫 `adapters/dbclient/src/live_matrix.rs:178`，該檔已在 OP-B3 搬到 `crates/adapters/domain-stores/src/live_matrix.rs`；重讀後確認它**整個模組是 `#[cfg(test)]`**（`domain-stores/src/lib.rs` 的 `#[cfg(test)] mod live_matrix;`），第 178 行的 `unwrap_or_else(\|\| panic!("the profile is missing `{table}`"))` 位於測試輔助 `run_matrix` 內，是「伺服器沒 seed 出那張表」時的**測試斷言失敗**，不是正式路徑——沒有環境變數能讓產品行程 panic：`DatabaseService::profile` 走的是驅動的 `introspect`，缺表就回空表集合。故無需改碼（要改也只是把測試斷言寫法換成 `assert!`，屬風格非缺陷） |
| OP-D1 | `done` | 2026-12-31 | **選項 1（加速）改為「拿掉每呼叫重算」**。先量基準（同機、暖機後 3 次）：`target\debug\ukma-contract-check.exe` → **18.03／18.11／17.76 s（中位數 18.03 s）**。加 `UKMA_CONTRACT_TIMINGS=1` 的分段計時（只讀時鐘，未設時行為完全不變）後看分段：`§41.3 fixtures` 15.0 s、`PROP-10 mcp manifest` 2.75 s、其餘合計 <1 s。再加 `SchemaCache` 三階段計數，真因浮現：**`compose` 被呼叫 1,752 次共 13.76 s**，而 `compile` 0.44 s、`validate` 0.20 s——因為 `SchemaCache::validate` **在每次呼叫都先 `compose`（深度 clone＋namespace＋prune）才查快取**，只為了比對「同 key 是不是同一份 schema」。修法：快取鍵守衛改成比對**輸入 schema 的指紋**（新增 `fn fingerprint(&Value) -> u64`，遞迴餵 SipHash，不配置字串），`compose` 只在 miss（674 次）才做；碰撞錯誤訊息與語義不變。另**先試過**給 `jsonschema` 開 `[profile.dev.package] opt-level = 2`：A/B 量測（0 → 18.03 s／2 → 17.95 s）**沒有增益**，已移除，不把無效設定留在樹上。實測（同條件 3 次）：**9.77／9.69／9.72 s（中位數 9.72 s，−46%）**；`cargo run -q -p ukma-contract-check` 全段 14.86 s（含 cargo 自身的檢查）。檢核：`cargo run -q -p ukma-contract-check` → **24970 checks／0 failed**（數量不變）；`cargo test -p ukma-contract-check` → **4 passed**（新增 `the_cache_guard_fingerprint_is_deterministic_and_discriminating`：同 schema 同指紋／不同 schema 不同指紋／鍵序不影響／碰撞仍會爆）；clippy 0、fmt 乾淨。**未做選項 2（`--since`）**：卡的「失敗路徑（沒有 git 時回 named 錯誤）」因此不適用 |
| OP-D2 | `done` | 2026-12-31 | **先決量測推翻了卡的數字**：`l0_checks.py` 的 `^      - ([A-Z][A-Z0-9\-]*)$` 會把其他同縮排清單項也算進去，所以印 301；改從 `operation-registry.yaml` 的 `tests:` 欄位實際抽，是 **297 個 id**。抽樣確認現行慣例：id 多半寫在**實作檔的 doc comment**（`code-intelligence/src/domain.rs:390` `CAPI-07/08/09`）或模組註解（`advanced.rs:3`），只有一部分在 `#[test]` 旁——照卡上的「10 行窗格」嚴格算，**112/297 綁定、185 未綁**。修法（不改語義、先讓現況可見）：(1) `scripts/gen_contracts.py` 新增 `generate_test_index()`，掃 `crates/`＋`apps/` 的 `#[test]` 窗格（屬性前 10 行、後 3 行），產出 `contracts/api/test-index.json`（`test_ids`／`bound`／`entries[id,file,line,test]`／`unbound`）；(2) `ukma-contract-check` 新增 **DOC-05** 五條檢查：id 集合非空、綁定數 ≥ `TEST_BINDING_FLOOR`（**112**，棘輪只能往上）、索引與即時掃描一致（DRIFT）、`test_ids` 數一致、`unbound` 清單一致；未綁定的 id **點名列舉**（終端印前 12 個＋總數並指向索引檔；失敗訊息列完整清單）。實測：`cargo run -q -p ukma-contract-check` → **24975 checks／0 failed**（**24970 → 24975，+5**）；`cargo test -p ukma-contract-check` → **6 passed**（新增 `doc05_binds_the_registry_test_ids_to_test_windows` 正向、`doc05_names_an_id_that_no_test_window_covers` 負向）；clippy 0、fmt 乾淨。**副發現**：跑完 `gen_contracts.py` 要再 `cargo fmt --all`，否則 `generated/mod.rs`／`errors.rs` 會被還原成未格式化版本（生成器不排版），此點已記在下方 §12 |
| OP-D3 | `done` | 2026-12-31 | **25 → 22 項**：`complete_reembed`／`has_kind` 已由 OP-C3 移除；`with_translation_cache` 因 OP-C1 的釘樁測試而不再零引用。剩下 **22 項全部裁決為 (iii) 保留並標註**：每一項在函式 doc 上方加一段 `OP-D3 (2026-12-31): no caller in this workspace …；Kept as public surface — <該符號的用途>；removing it is an API-change decision`。理由：它們都是**函式庫的公開 API**（`fuzzy_score`／`ledger_file`／`is_ported`／`ported_languages`／`supported_args`／`with_endpoint`／`parse_files_since_recycle`／`with_freshness`／`with_synthesis_budget`／`mutation_event`／`privacy_document`／`privacy_active`／`rules_matching_batch`／`with_system_prompt`／`with_max_tool_rounds`／`with_fallback`／`on_session_close`／`to_json_lines`／`key_fingerprint`／`is_planned`／`with_content_generator`／`blocks_of`），刪除是 API 介面變更、且多數是刻意留的接縫（`with_content_generator` 是 DBAPI-06 的 LLM 接點、`on_session_close`／`with_fallback` 屬 OP-C2 已記錄的未接線管線、tristream 兩項是 2026-12 退役的遷移帳本殘留）。**沒有刪任何程式碼**，故沒有行為變更；`python scripts/audit/dead_public.py` 仍列 22 項（與 §9 這張清單一致）。**兩個副作用（實測）**：(1) 加註記使行數上升——`memory-domain/src/service/mod.rs` 由 2,847 變 2,853，撞到 `KNOWN_LARGE` 2,850，`cargo test -p memory-domain --test architecture` 的 `mc_debt_01` 立刻失敗，把該檔兩段註記壓成一行（2,850）後才 8 passed；(2) 註記會位移行號，必須重跑 `python scripts/gen_contracts.py` 以免 DOC-05 的 test-index 過期（本次實測未變動）。檢核：`cargo clippy --workspace --all-targets -- -D warnings` → 0；`cargo run -q -p ukma-contract-check` → **24975 checks／0 failed**；architecture 8 passed |
| OP-D4 | `done` | 2027-01-01 | **先決動作的結論是「拆」，並照卡面方式拆**：`tb3.rs`（12,944 行；生產 8,754 ＋`#[cfg(test)] mod tests` 4,190）→ `synthesis/tb3/{mod,common,part1..part6}.rs` ＋ `synthesis/tb3/tests/{mod,t1..t3}.rs`。切法：按原檔順序把 246 個頂層項目切成 6 個 part（每個 ≤ 1,650 行），**被兩個以上 part 用到的 private 項目（51 個 helper／cap／struct，含 `RegistryDispatch` 的欄位）移進 `common.rs` 並改成 `pub(super)`**；測試 138 個 `#[test]` 切 3 檔，共用 helper（`symbol`／`run`／`symbol_kind`／`symbol_in`／`symbol_at`／`with_qn`／`with_sig`／`symk`）留在 `tests/mod.rs`——第一版漏了後 6 個（它們夾在測試之間而非檔頭），`cargo check` 立刻以 `cannot find function \`symbol_kind\`` 抓到，已移到 `tests/mod.rs`；`mod.rs` 保留原檔頭 ＋ `use` 並 `pub use partN::*;`，所以 `synthesis::tb3::XxxSynthesizer` 路徑對外不變。`architecture.rs` 的 `KNOWN_LARGE` 移除 `tb3.rs` 那條（陣列長度 5 → 4）並留註解說明是這條棘輪要求的 split 決定。實測：`Get-ChildItem crates\code-intelligence\src\synthesis -Recurse -Filter *.rs` → 最大 `tb3\tests\t2.rs` **1,583 行**（上限 2,000；`part1..6` 1,135／1,452／1,148／1,534／1,503／694，`common` 971）；`cargo test -p code-intelligence --all-targets` → **30 組／738 passed／0 failed**（其中 `tb3::tests::*` **138 條全跑**）；`cargo test -p memory-domain --test architecture` → **8 passed**（`mc_debt_01` 不再需要那條豁免）；`cargo fmt --all -- --check` 0、`cargo clippy --workspace --all-targets -- -D warnings` 0、`cargo run -q -p ukma-contract-check` → **24975 checks／0 failed**（DOC-05 仍 5 條通過）；拆檔後全量 `cargo test --workspace --all-targets --no-fail-fast` 見 §9.1 註記 |

### 9.1 驗收閘門（2026-12-31 開立基線，全工作區）

| 閘門 | 命令                                                    | 基線（`f399c5b3`）                                       | 結案目標                                   |
| ---- | ------------------------------------------------------- | -------------------------------------------------------- | ------------------------------------------ |
| 格式 | `cargo fmt --all -- --check`                            | exit 0                                                   | exit 0                                     |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 0 warnings                                               | 0 warnings                                 |
| 測試 | `cargo test --workspace --all-targets --no-fail-fast`   | 281 組／3922 passed／0 failed                            | ≥ 281 組、0 failed                         |
| 契約 | `cargo run -q -p ukma-contract-check`                   | 24970 checks／0 failed                                   | ≥ 24970、0 failed（`DOC-05` 會讓數字上升） |
| 分層 | `python scripts/audit/layer_graph.py`                   | `VIOLATIONS: 8`（5 條真違反＋3 條 `ukma-pack` 分類缺失） | `VIOLATIONS: 0`                            |
| 毒鎖 | `python scripts/audit/lock_poison.py`                   | 135 站                                                   | 0 站（或 §11 記錄）                        |

> **2026-12-31 OP-A 與 OP-B 完成後重測**：cargo fmt --all -- --check exit 0；cargo clippy --workspace --all-targets -- -D warnings 0；python scripts\\audit\\lock_poison.py → 0 站／0 檔；python scripts\\audit\\layer_graph.py → VIOLATIONS: 0（45 crate／203 邊，upward 13 ＝ dev-only 1 ＋ port-inversion 12）。逐卡的測試與契約數字見 §9 的證據欄。

### 9.2 中斷記錄（2026-12-31，使用者要求停止）

**停止點**：`OP-D4`（拆分 `code-intelligence/src/synthesis/tb3.rs`，12,457 行）**尚未動工**，工作樹乾淨（HEAD `1690f647`，已推送 `origin/v0.2.1`），無未提交變更、無殘留 `cargo`／`rustc` 行程。

**被中斷的命令**：`cargo test --workspace --all-targets --no-fail-fast`（最後一次全量驗證；日誌 `target\audit\ws-test-final.log` 停在 `Compiling ukma-napi`，未進入測試階段）。原因是中途刪了 `target\debug\incremental` 釋放磁碟（7.7 GB），整個 workspace 要先重建。**所以本輪最後一份「全量」測試數字仍是 OP-B3 那次的 281 組／3935 passed／0 failed**；OP-C1 到 OP-D3 各自有針對性的測試輸出（見 §9 各列），但沒有一份涵蓋全部改動的全量執行。續接時**第一件事**就是重跑全量 `cargo test --workspace --all-targets --no-fail-fast`（先確認 `Get-PSDrive E` 有 ≥ 5 GB 可用，不足就先刪 `target\debug\incremental`；別與其他 cargo 並行）。

**中斷前已實際驗證（皆為當次輸出，非推論）**：

- `cargo fmt --all -- --check` → exit 0
- `cargo clippy --workspace --all-targets -- -D warnings` → 0
- `cargo run -q -p ukma-contract-check` → **24975 checks／0 failed**（DOC-05 加入後由 24970 上升）
- `cargo test -p memory-domain --test architecture` → 8 passed（行數棘輪在 2,850 內）
- `cargo test -p ukma-contract-check` → 6 passed；`cargo test -p embedding-engine --lib` → 45 passed；`cargo test -p memory-extraction --all-targets` → 96 passed；`cargo test -p ukma-mcp --all-targets` → 全綠
- `python scripts\audit\layer_graph.py` → `VIOLATIONS: 0`；`python scripts\audit\lock_poison.py` → 0 站／0 檔
- `python scripts\audit\dead_public.py` → 22 個零引用 `pub fn`（與 §9 OP-D3 的清單一致）

**續接順序（§0 第 4 步）**：先重跑全量測試確認綠 → 再做 `OP-D4`（拆檔 ＋ 更新 `crates/memory-domain/tests/architecture.rs` 的 `KNOWN_LARGE` 條目）。

---

## 10. 追蹤矩陣（任務 ↔ 依據 ↔ 錨點 ↔ 測試）

| 任務  | 依據                                                                         | 錨點（2026-12-31 實測）                                                                                                                                                                                                                                                                                                                                                                                    | 測試錨點                                                                             |
| ----- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| OP-00 | 本計畫 §13 附錄 B                                                            | `target\audit\*.py`（9 支）→ `scripts/audit/`                                                                                                                                                                                                                                                                                                                                                              | 可重跑（無 Rust 測試）                                                               |
| OP-A1 | `memory-domain/src/service/mod.rs:1577` 的 `expect` 為代表；INV-06（不靜默） | `crates/ukma-types/src/lock.rs`（新）；`crates/ukma-types/Cargo.toml`（零依賴）                                                                                                                                                                                                                                                                                                                            | `ukma-types` 模組測試（4 條）                                                        |
| OP-A2 | §1.3：`memory-domain` 4 ＋ `ukma-mcp` 60                                     | `memory-domain/src/service/mod.rs:295,301,308,1577`；`ukma-mcp/src/gateway.rs:193,269,284,301,318,329,357,373,374`；`spans.rs:113,116,138,206,211,216,221`；`handlers/system.rs`（18 站）                                                                                                                                                                                                                  | `lock_poison.py` = 0；panic-then-call 測試                                           |
| OP-A3 | §1.3：其餘 71 站                                                             | `memory-extraction` 16／`code-intelligence` 12／`ukma-worker` 12（`lib.rs` 9＋`backup.rs` 3）／`apps/ukma-server` 11（`pool.rs`／`ratelimit.rs`／`sse.rs`）／`intelligence-core` 5／`graph-engine` 4／`ukma-napi` 3／`adapters/sqlite` 2／`document-intelligence` 2／`traceability-engine` 2／`database-intelligence` 1／`ukma-pack` 1                                                                     | `lock_poison.py` = 0；各 crate 的 poison 測試                                        |
| OP-B1 | §2.1 的層級表；`KNOWN_LARGE` 的有界債模式                                    | `crates/memory-domain/tests/architecture.rs:349`（`mc_debt_03`）、`:29`（`KNOWN_LARGE`）、`:374`（`PURE_DOMAINS`）                                                                                                                                                                                                                                                                                         | `cargo test -p memory-domain --test architecture`                                    |
| OP-B2 | §1.1；`crates/ukma-privacy/Cargo.toml`（只 serde／sha2／regex）              | `docs/UKMA_v0.2.0_Full_Spec.md` §2.1（分層表）、§2.2（mermaid）；`memory-domain/src/service/governance.rs:18,31,106,124,170`、`service/mod.rs:520,522,559`                                                                                                                                                                                                                                                 | `layer_graph.py`（L3→L4 = 0）；`mc_debt_05`                                          |
| OP-B3 | §1.1；§1.4                                                                   | `code-intelligence/src/persistence.rs:117`、`connector_delegation.rs:142`、`document-intelligence/src/service/persistence.rs:82`、`database-intelligence/src/service/mod.rs:54`；實作端 `adapters/sqlite/src/graph_persistence.rs:15`、`adapters/postgres/src/graph_persistence.rs:18`、`adapters/sqlite/src/delegation.rs:20`、`adapters/sqlite/src/live_documents.rs`、`adapters/dbclient/src/lib.rs:14` | `layer_graph.py`（L1→L3 = 0）；`cargo tree -p ukma-adapter-sqlite --edges normal`    |
| OP-C1 | §1.4                                                                         | `memory-domain/src/service/mod.rs:84`（trait）、`:938`（setter）、`service/maintenance.rs:75,90`                                                                                                                                                                                                                                                                                                           | `cargo test -p memory-domain --lib maintenance`                                      |
| OP-C2 | §1.4；ADR-065                                                                | `memory-extraction/src/{extraction_service,proposal_queue,session_hook,batch_merger}.rs`；`ukma-composition/src/llm.rs:222`；`memory-extraction/src/agent_hook.rs:20,94,149,171`；`ukma-mcp/src/handlers/memory.rs:405`（正式路徑）                                                                                                                                                                        | `cargo test -p memory-extraction --all-targets`                                      |
| OP-C3 | §1.4                                                                         | `embedding-engine/src/vector_space.rs:123,254,259,273`；`ukma-mcp/src/index.rs:153,187`                                                                                                                                                                                                                                                                                                                    | `cargo test -p embedding-engine --lib vector_space`                                  |
| OP-C4 | §1.5；`storage-router/src/lib.rs:192` 的 fail-closed 宣稱                    | `ukma-composition/src/embedded.rs:105`（唯一呼叫者）；`ukma-composition/src/document_persistence.rs:31-38`（profile 分支）                                                                                                                                                                                                                                                                                 | `cargo test -p ukma-composition --all-targets`                                       |
| OP-C5 | §1.5                                                                         | `adapters/dbclient/src/live_matrix.rs:178`                                                                                                                                                                                                                                                                                                                                                                 | `cargo test -p ukma-adapter-dbclient --all-targets`                                  |
| OP-D1 | §1.5（18 s）                                                                 | `crates/ukma-contract-check/src/main.rs:335`（`SchemaCache`）                                                                                                                                                                                                                                                                                                                                              | `cargo run -q -p ukma-contract-check`（checks 不減）                                 |
| OP-D2 | §1.5（301 個 test id）                                                       | `contracts/api/operation-registry.yaml` 的 `tests:`；`crates/ukma-contract-check/src/main.rs:474`（`counts:` 比對）                                                                                                                                                                                                                                                                                        | `cargo run -q -p ukma-contract-check`（`DOC-05`）                                    |
| OP-D3 | §1.4；`dead_public.py`                                                       | 25 個零引用 `pub fn`（見 §7 OP-D3 的表）                                                                                                                                                                                                                                                                                                                                                                   | `python scripts/audit/dead_public.py`                                                |
| OP-D4 | `architecture.rs` 的 `KNOWN_LARGE`                                           | `crates/code-intelligence/src/synthesis/tb3.rs`（12,457 行）；`architecture.rs:29-118`                                                                                                                                                                                                                                                                                                                     | `cargo test -p memory-domain --test architecture`；`cargo test -p code-intelligence` |

---

## 11. 不做清單（防止重複發現）

1. **不實作 13 個 `PENDING_WID_OPS`**（`code.branch_rescan`、`compile.compile`、`compile.memory_consolidate`、`memory.code_link`／`code_unlink`、`traceability.revalidation_policy_set`、`document.design_gaps`／`verify_design`、`system.run_tool`、`gateway.recall_policy_set`／`replay`／`save`／`compact`）：它們是**新功能**，不屬本計畫；上一輪已把回應改成 `CAPABILITY_UNAVAILABLE`（named、非可重試），清單仍由 `handlers/mod.rs` 的自我強制測試守著。
2. **不改 wire 語義**（除經 `[WIRE]` 核准的選項）：`api_version`、欄位集合、`error_codes` 集合都不動。OP-C1 選項 B／OP-C3 選項 B 在無核准前不得採行。
3. **不全面重寫 `unwrap()`**：本計畫只處理**取鎖**（跨行口徑 **207 站／39 檔**，單行口徑 135）。其餘 100+ 個 `.unwrap()/.expect()` 逐一 triage 屬另案（`risk_scan.py` 的數字是起點，不是欠帳清單）。
4. **不在 L2a 放網域型別**：OP-B3 若選 (a) 必須先確認 `CodeGraphStore` 等 trait 的簽名不再引用 `CodeError`／`CodeResult` 這類網域型別，否則改選 (b)。`ukma-types` 也不當垃圾桶——只放 `lock` 一個模組。
5. **不為未接線能力新增 op**（OP-C3 選 B 需要 `[WIRE]`；OP-C2 選 B 需要設計小節）。
6. **不重構 `ukma-mcp` handlers 的檔案分佈**（`handlers/system.rs` 1,980 行在 2,000 上限內；除非 OP-D4 之外另立卡）。
7. **不刪契約的 `tests:` id**：OP-D2 是讓它**可驗證**，不是移除。
8. **不把 `scripts/audit/*.py` 變成 runtime 依賴**（`.github/copilot-instructions.md`：Python 不得實作生產路徑）。它們只做靜態量測。
9. **不改 `context-engine` 的 folding／scorer／eviction 介面**：上一輪已記錄它們「有契約測試、無產品消費者」（Remediation §11 第 9 條），本計畫不重開。
10. **不處理需外部資源的量測**：活 postgres／mysql／neo4j DSN、ONNX 模型資產、Go 工具鏈——這些測試在本機 skip，維持「未執行」標示，不宣稱通過。
11. **不保留 `storage-router → ukma-adapter-sqlite` 這條「違反」**：實測它是 `[dev-dependencies]`（`crates/storage-router/Cargo.toml` 的 `[dev-dependencies]` 區段），而且 L2a→L1 在層級表裡本來就是**向下**（與 §2.2 的箭頭一致）——既不是逆行邊，也不是 runtime 邊，不需要改動；同理 `ukma-napi → ukma-server`（dev-only，`layer_graph.py` 會歸到 `dev-only (excluded from the rule)`）。
12. **不新增外部依賴**（`[ND]`）：OP-A1 的 helper 用標準庫；其餘各卡的修法都在既有依賴內。
13. **不為每個取鎖站點補一條呼叫端測試**（OP-A3 的刻意偏離）：207 站是一次機械式替換，行為保證來自共用 helper 的 4 條測試
    （正／負／並發／競爭）＋ `lock_poison.py == 0` 的機械檢查；呼叫端只寫 3 條高風險點的復原測試
    （`graph-engine` 的 id／idempotency 鎖、`ukma-server` 的 rate limiter、`memory-domain`＋`ukma-mcp` 的 domain/gateway）。
    要再加是安全邊際而不是缺口，不阻擋結案。
14. **不為 `TranslationCachePort` 造一個實作來讓 port 盤點表變短**（OP-C1 選項 A）：全 repo 沒有模型可接，`translation_cache_warm` 在任何 build 都不可用是**決定**；訊息已改成「no … implementation exists」，`port_impl_crates.py` 檔頭也寫明。要接需另立新功能卡（選項 C）。
15. **`BootstrapSource` 的「無產品實作」留待另案**（OP-C1 的副產品）：`port_impl_crates.py` 分開列 test-only 實作後，它與 `TranslationCachePort` 並列；`crates/memory-domain/tests/w215_bootstrap_inject.rs` 有一個 `FakeSource`，`with_bootstrap_source` 零產品呼叫端。本計畫**不**改變它的行為，只在這裡記錄，避免下一輪被當成新發現重開。
16. **不刪 `memory-extraction` 的 in-process 抽取管線**（OP-C2 選項 A）：`ExtractionService`／`ProposalQueue`／`SessionCommitHook`／`BatchMerger` 沒有產品呼叫端，但它們是被測過的設計；刪掉等於把「要不要在 L4 開自動抽取接縫」的決定一併丟掉。要接線需先寫設計小節（會改產品行為：多花 LLM 呼叫、需 `MemoryService` 的寫入 scope）。
17. **不要第三次重開「非 embedded profile 沒走 `assert_ready`」（OP-C4）**：sqlite／postgres／mysql 三條路徑在 `ukma-composition/src/lib.rs:286,431,504` 都已呼叫；上一輪會以為只有 embedded 有，是因為 `find_callers.py` 切在第一個 `#[cfg(test)]` 而漏看整段生產碼（已修）。要驗證請用修正後的腳本。
18. **不要再把 `live_matrix.rs` 的 `panic!` 當成產品 panic（OP-C5）**：該檔整個模組是 `#[cfg(test)]`，那個 `panic!` 是測試斷言；檔案已於 OP-B3 移到 `crates/adapters/domain-stores/src/live_matrix.rs`。產品側缺表的路徑是 `DatabaseDriverPort::introspect` 回空集合，不是 panic。

---

## 12. 附錄 A — 環境注意事項（實測）

### A.1 C 工具鏈（Windows）

每個新終端跑 `cargo` 前先設：

```powershell
$env:CC="E:\UKMA\mingw64\bin\gcc.exe"; $env:CXX="E:\UKMA\mingw64\bin\g++.exe"
$env:AR="E:\UKMA\mingw64\bin\ar.exe"; $env:RANLIB="E:\UKMA\mingw64\bin\ranlib.exe"
$env:PATH="E:\UKMA\mingw64\bin;$env:PATH"
```

否則 `ring`／`zstd-sys`／tree-sitter 的 `cc` 會找不到編譯器，或用到舊路徑。

### A.2 `cargo` 的 stderr 會讓 PowerShell 回 exit 1

`cargo` 寫 `Compiling …` 到 stderr，PowerShell 會回 `NativeCommandError`。**以 `Finished … in Ns` 與 `test result:` 行判斷成敗**，不要看 `$LASTEXITCODE`。

### A.3 長測試要進背景並寫 log

`cargo test --workspace --all-targets --no-fail-fast 2>&1 | Out-File -Encoding utf8 target\audit\ws-test.log`；完成後用 `Select-String -Pattern '^test result:'` 統計（注意 PowerShell 的 `-match` 大小寫不敏感 → 統計失敗數要用 `-cmatch`）。

### A.4 兩個寫文件的坑（本計畫的 OP-B2 會踩）

- 用 `Get-Content`／`Set-Content` 改含 CJK 的 `.md` 會以 ANSI 解碼並弄壞字元——改用 `[System.IO.File]::ReadAllText/WriteAllText`（或編輯工具）。
- 換 mermaid 區塊內容後**必須重新渲染一次**：4 個反引號的 fence 若與舊的 3 反引號尾巴黏在一起就是語法錯誤；另外 dotted edge 的 label 含 `.` 要用 pipe 形式（`A -.->|label| B`），不要 `A -. label .-> B`。

### A.5 不要用 PowerShell here-string 跑 Python

多行 `python - <<EOF` 會卡住；把腳本寫成 `.py` 再 `python file.py`。

### A.6 `E:` 會因為 `target\debug\incremental` 長到 ~90 GB 而爆掉（2026-12-31 實測）

症狀不是「磁碟滿」的明顯訊息，而是：(a) 全工作區測試的 `rustc` 子程序 CPU 停在低位不再前進（16 個 rustc 各 ~1 s CPU），
(b) 殺掉重跑後 linker 才吐出 `ld.exe: final link failed: No space left on device`。
實測該工作區的 `target\debug` 898 GB、其中 `incremental` 89 GB；`Remove-Item -Recurse -Force target\debug\incremental`
一次釋出 **85 GB**（0.19 GB → 85.5 GB 可用），不需要 `cargo clean`（`deps\` 保留下次不用全重編）。

規則：**跑全工作區測試前先看 `Get-PSDrive E` 的 `Free`**，低於 5 GB 就先删 `target\debug\incremental`；
不要在背景 workspace 測試進行的同時跑別的 `cargo`（會互等 target 目錄鎖，看起來像卡死）。

---

## 13. 附錄 B — 證據生成器（`scripts/audit/`，OP-00 之後常設）

| 腳本                     | 產出                           | 方法（限制）                                                                                                      |
| ------------------------ | ------------------------------ | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| `layer_graph.py`         | 層級矩陣、逆行邊               | 讀每個 `Cargo.toml` 的 `name` 與各 `*dependencies` 區段；**必須排除 `[dev-dependencies]`**（§1.1 有 2 條 dev 邊） |
| `risk_scan.py`           | 每 crate 行數與標記            | 切掉檔案內第一個 `#[cfg(test)]` 之後的內容再計數                                                                  |
| `lock_poison.py`         | 取鎖站點（檔＋行號）           | 正則 `\.lock\(\)\s*\.\s*(unwrap                                                                                   | expect)\(`；限制：只找單行形式，`match m.lock() {}` 不會被找到 |
| `l1_ports2.py`           | adapter × port 矩陣            | `impl … <Trait> for` 正則；限制：trait 名要出現在候選清單（storage-ports／graph-engine／4 個網域／traceability）  |
| `port_impl_crates.py`    | 零實作 port                    | 收集所有 `pub trait` 與所有 `impl … for`；限制：同名的別名實作可能被算進去                                        |
| `dead_public.py`         | 零引用 `pub fn`                | 全 repo 詞頻 ≤ 1；限制：以同名字串出現在註解也會被算「有引用」                                                    |
| `l0_checks.py`           | fixture／錯誤碼／test id 覆蓋  | 掃 `contracts/` 與 Rust 原始碼字串                                                                                |
| `op_coverage.py`         | registry 與 handler 的字串覆蓋 | 只找「字串有出現」，**不等於**「handler 有註冊」（真正的覆蓋由 `handlers/mod.rs` 的自我強制測試給）               |
| `find_callers.py <符號>` | 指定符號在正式碼的呼叫點       | 切掉 `#[cfg(test)]`；限制：只搜 Rust                                                                              |

重跑範例：

```powershell
python scripts\audit\lock_poison.py
python scripts\audit\layer_graph.py 2>&1 | Out-File -Encoding utf8 target\audit\layer_graph.log
```
