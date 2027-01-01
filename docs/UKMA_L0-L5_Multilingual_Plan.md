# UKMA L0–L5 多語言檢索全面支援實作計畫（2027-01-01 開立）

| 項目     | 內容                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 目的     | 讓 UKMA 的**檢索**在六層（L0 契約 → L5 表面）對多語言全面有路可走：語言訊號（偵測／正規化）、分詞與正規化、策略規劃、語言分片、wire 已宣告欄位的履約、設定與可檢核的品質閘                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 依據     | 2027-01-01 的重新盤點（§1，逐行重讀錨點）；`docs/Fractal_Memory_Spec.md` §1.1／§11；`docs/fractal-memory-architecture.md` §10（設計背景，非權威）；`docs/UKMA_L0-L5_Remediation_Plan.md` 與 `docs/UKMA_L0-L5_Optimization_Plan.md`（前兩輪，均已結案）                                                                                                                                                                                                                                                                                                                                                                                                     |
| 範圍     | 只做**檢索路徑**的多語言缺口：語言偵測接線、BCP-47 正規化、CJK/非拉丁分詞與 analyzer 宣告誠實化、`retrieval_engine::plan` 接線、`ukma.language` 分片生產者、`document.search.languages` 履約、`[language]` 設定、翻譯快取、E2E 品質閘                                                                                                                                                                                                                                                                                                                                                                                                                      |
| 不在範圍 | 語意翻譯（LLM 翻譯）做為預設查詢路徑；新增操作；live DB／ONNX 資產量測；SDK（Go/Python/TS）改動                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 起點基線 | 2026-12-31 實測：`cargo test --workspace --all-targets --no-fail-fast` → **281 組／≥3,935 passed／0 failed**；`cargo run -q -p ukma-contract-check` → **24,975 checks／0 failed**（中位 **9.72 s**）；`cargo fmt --all -- --check` 乾淨；`cargo clippy --workspace --all-targets -- -D warnings` → 0；`python scripts\audit\layer_graph.py` → **45 crate／203 內部邊／VIOLATIONS 0**；`python scripts\audit\lock_poison.py` → **0 站／0 檔**；`python scripts\audit\dead_public.py` → 22 支零引用 `pub fn`；registry **337 ops**（17 網域）／**71 events**／**50 scopes**／**53 closed error codes**；`contracts/api/test-index.json` → 297 ids／112 bound |
| 驗收指令 | `cargo fmt --all -- --check`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test --workspace --all-targets --no-fail-fast`・`cargo run -q -p ukma-contract-check`（另加 `python scripts\audit\lang_coverage.py`，見 ML-00）                                                                                                                                                                                                                                                                                                                                                                                                              |
| 任務總數 | **25 張**（前置 1 ＋ A 6 ＋ B 8 ＋ C 3 ＋ D 3 ＋ E 2 ＋ F 2）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 量測腳本 | `scripts/audit/*.py`（9 支既有）＋ 本計畫新增 `scripts/audit/lang_coverage.py`（ML-00）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |

> **治理聲明（標記語義）**
>
> - `[WIRE]`：**契約層**變更（operation registry／JSON Schema／欄位語義／錯誤碼集合／回應值語義）——依 `.github/copilot-instructions.md`（_Ask for explicit architecture approval before changing wire-level public API semantics_），須先在 §10.2「待核准」欄寫下來源與範圍；**未核准前不得採行**（可改採同卡的無 wire 選項）。
> - `[BEHAV]`：不改契約形狀，但會改變**結果集合或排序**的行為變更——不需核准，但必須在 §10 該列「備註」寫明理由與測試，否則視為未完成。
> - `[ARCH]`：不改 wire 的結構／分層／依賴方向決定——必須寫進 §10「備註」。
> - `[ND]`：不新增外部依賴（本計畫所有卡都不新增；`jieba-rs 0.7` 已在 `crates/ukma-composition/Cargo.toml:46`）。
>
> **測試紀律**：每個新行為都要有 Rust 測試覆蓋**正向、負向、授權、版本、失敗**五條路徑；「已通過」一律以實際執行輸出為準——未執行不得寫 `done`。
>
> **目前進度（2027-01-01 更新）**：25 張中 **25 張 `done`**（ML-00、ML-A1、ML-A2、ML-A3、ML-A4、ML-A5、ML-A6、ML-B1、ML-B2、ML-B3、ML-B4、ML-B5、ML-B6、ML-B7、ML-B8、ML-C1、ML-C2、ML-C3、ML-D1、ML-D2、ML-D3、ML-E1、ML-E2、ML-F1、ML-F2），**0 in-progress**，**0 張 `blocked`**，**0 張 `todo`**。`done` 的證據與日期見 §10 檢查點日誌；ML-A3 採非 wire 選項 B、ML-D2 經 `[WIRE]` 核准後實作（偏差見 §12）。

---

## 0. 續接協議（中斷可續接的唯一機制）

工作樹與本文 §10 是唯一狀態源。任何新 session 接手時**不得**依對話 transcript 重建狀態，必須依序：

1. 讀 §10 檢查點日誌，找**最後一個** `done`／`in-progress` 任務；
2. 對每個標 `done` 的任務，用其任務卡的「檢核」命令至少重跑一次（`cargo check -p <crate>` 可作快速篩）；
   不綠 → 回退 `in-progress` 並在備註寫明哪條測試失敗；
3. `git status --porcelain` ＋ 內容 grep 確認產出真的在樹上（歷史誤判：說做了其實沒落盤、以為沒做其實已落盤）；
4. 取**第一個** `todo` 任務，先做該卡片的「先決動作」（若有），再改 `in-progress`；
5. 同一時間**最多一張** `in-progress`；跨階段依賴見 §2；
6. 收工（或中斷）前，把當前任務狀態寫回 §10：證據欄填「命令 ＋ 結果摘要 ＋ 日期」。

狀態語義：

| 狀態          | 含義                                                               |
| ------------- | ------------------------------------------------------------------ |
| `todo`        | 未開始                                                             |
| `in-progress` | 進行中（同時最多一個）                                             |
| `blocked`     | 被外部閘門擋住（`[WIRE]` 未核准／live DB／模型資產），原因寫入備註 |
| `done`        | 檢核命令全綠且產出已落盤                                           |
| `closed`      | 評估後明確不做（理由寫入 §12，防止被再次「發現」）                 |

中斷在任務中間時：把該任務保持 `in-progress`，並在備註寫「已改哪些檔／下一步是哪一行」。

---

## 1. 證據等級與 2027-01-01 重新盤點實測

| 等級   | 含義                                      | 必要動作                                                               |
| ------ | ----------------------------------------- | ---------------------------------------------------------------------- |
| `已核` | 本輪以 `read_file`／`grep` 逐行重讀過錨點 | 可直接動手                                                             |
| `待核` | 來自推論或二手敘述，錨點或語義未逐行重讀  | 動手前必須執行卡片上的「先決動作」；若缺陷已不成立 → `closed` 並寫 §12 |

### 1.1 語言訊號的產品程式碼覆蓋（實測）

掃描法：`grep` 全部 `crates/**/*.rs`，再排除 `#[cfg(test)]` 內的匹配（`scripts/audit/find_callers.py` 的切法：切在檔尾的 `#[cfg(test)] mod`）。

| 符號                                                  | 定義錨點                                                           | 產品呼叫／實作點                                                                                                                  | 判定                                                 |
| ----------------------------------------------------- | ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| `detect_language`                                     | `memory-domain/src/language.rs:293`                                | **0**（只有 `language.rs` 自己的單元測試）                                                                                        | **D-01**：偵測器存在但未接線                         |
| `is_mixed_script` / `candidate_tags`                  | `memory-domain/src/language.rs:141` / `:155`                       | **0**（同上）                                                                                                                     | **D-01**                                             |
| `cross_lingual_gate`                                  | `memory-domain/src/language.rs:405`                                | **0**                                                                                                                             | **D-02**：跨語言合併閘未接線                         |
| `preferred_language` / `confident_preferred_language` | `memory-domain/src/language.rs:502` / `:545`                       | `memory-domain/src/service/search_ops.rs:1189,1764`（語料偏好）                                                                   | 已接線（只影響排序；不是偵測）                       |
| `language_shard`                                      | `storage-ports/src/sharding.rs:50`                                 | `storage-router/src/lib.rs:120`                                                                                                   | 有消費端                                             |
| `LANGUAGE_METADATA_KEY = "ukma.language"`             | `storage-ports/src/sharding.rs:38`                                 | 讀者：`sharding.rs:132`（`ShardedVectorStore::upsert`）；**生產者 0**                                                             | **D-05**：所有向量走 shard 0（分片是空轉的契約）     |
| `shard_of`                                            | `memory-domain/src/language.rs:36`                                 | **0**                                                                                                                             | **D-05**（尾巴）                                     |
| `CjkAnalyzer`（trait）＋ `JiebaCjkAnalyzer`           | `memory-domain/src/search.rs:95`；`ukma-composition/src/cjk.rs:31` | `ukma-composition/src/attach.rs:311-324`（`UKMA_CJK_ANALYZER` env 才接）                                                          | 有實作但**預設關**（單字元 CJK 粒度）— **D-13/D-14** |
| `TranslationCachePort`                                | `memory-domain/src/service/mod.rs:87`                              | 實作 **0**；`with_translation_cache` 的產品呼叫 0；`translation_cache_warm` 永不可用（`service/maintenance.rs:70-94` 有誠實訊息） | **D-12**                                             |
| `retrieval_engine::plan` / `QueryHints`               | `retrieval-engine/src/lib.rs:557-604`                              | 產品呼叫 **0**（只有 `retrieval-engine` 自身與 `ukma-integration/tests/retrieval_flow_e2e.rs`）                                   | **D-06**：`Strategy::CrossLingual` 從不被規劃        |

### 1.2 wire 上的語言欄位 × 實作（實測）

| 欄位（契約）                                                                                                                                                   | 形狀                                 | 實作讀取點                                                                   | 判定                                          |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ | ---------------------------------------------------------------------------- | --------------------------------------------- |
| `memory.search` → `wire.MemoryQuery.language`                                                                                                                  | nullable string（BCP-47）            | `memory-domain/src/search.rs:245`（`passes_filter`，**字串相等**）           | 有履約；無正規化 → **D-03**                   |
| `memory.store_episode` → `language`                                                                                                                            | **required**（BCP-47）               | 寫入 episode                                                                 | 有履約（呼叫端宣告）                          |
| `memory.extract`／`propose_fact`／`put_working_block`／`register_procedure_candidate`／`commit_reconsolidation`／`update_revision`／`rule_search` → `language` | string／nullable 視 op               | 各自寫入／查詢                                                               | 有履約                                        |
| `document.search` → `languages`                                                                                                                                | string[]                             | **無人讀取**（`document-intelligence/src` 對 `.languages` 的 grep 為空）     | **D-07**：已宣告篩選器靜默 no-op              |
| `document.ingest`／`parse_preview`／`describe_media` → `language_hint`                                                                                         | nullable string                      | 只餵給 media provider（`media_provider.rs:224` 的 `-l`）                     | 部分履約（未落 document 語言）                |
| `memory.search` 的回應                                                                                                                                         | `items`（含 `language`）＋ `partial` | `contracts/schema/v1/memory.search.response.schema.json`：**無 `report` 欄** | 頻道 report 是內部記錄 → 本計畫不改 wire 形狀 |

> **判定用途**：最後一列決定了 ML-A1／ML-C1 的報告只能寫在內部 `ChannelReport`（`executed`／`skipped`／`defaults`），不是 wire 變更；若要把它放上 wire → 需 `[WIRE]` 另案。

### 1.3 adapter 的 analyzer 宣告 × 實際 tokenizer（實測）

| Adapter                   | 宣告（`fulltext_analyzers`）                                     | 實際 tokenizer                                                                           | CJK 行不行                                        |
| ------------------------- | ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | ------------------------------------------------- |
| sqlite                    | `["icu-v1", "cjk-jieba-v1"]`（`adapters/sqlite/src/lib.rs:494`） | `storage_ports::testing::InMemoryFullText`：小寫＋**CJK 2-gram**（`testing.rs:357-382`） | 可以（bigram），但**不是 jieba** → **D-10**       |
| embedded                  | `icu-v1`（測試）                                                 | 同上                                                                                     | 同上                                              |
| postgres                  | `["postgres-simple"]`（`adapters/postgres/src/lib.rs:1167`）     | 伺服器 `simple` 設定（`lib.rs:843-870` 已註明不分 CJK）                                  | **不行**（只有同一空白分隔 run 才命中）→ **D-11** |
| mysql                     | `["ngram-v1"]`（`adapters/mysql/src/lib.rs:1005`）               | `FULLTEXT ... WITH PARSER ngram`（`lib.rs:159`，2-gram）                                 | 可以；對拉丁的 2-gram 效果待量（**D-10** 註記）   |
| qdrant／neo4j／filesystem | `[]`                                                             | 無 fulltext                                                                              | 不適用                                            |

> 另有 `code-intelligence/src/fts5.rs` 的 `nodes_fts`（FTS5 預設 `unicode61`，`:276-280`）**0 個產品消費者**（只有自己的測試）→ **D-09**；`code-intelligence/src/search.rs` 的 tokenizer（`:56`）會把一整段 CJK 當**一個** token。

### 1.4 量測基線與腳本

- 既有腳本（`scripts/audit/`）：`layer_graph.py`、`risk_scan.py`、`lock_poison.py`、`l1_ports2.py`、`port_impl_crates.py`、`dead_public.py`、`l0_checks.py`、`op_coverage.py`、`find_callers.py`（＋`README.md`）。
- **無**任何一支量測「語言覆蓋」（§1.1–§1.3 是本輪以 grep 手動做出的）→ ML-00 會把它常設化。
- 2026-12-31 實測數字見頁首「起點基線」；**ML-00 必須重測一次並覆寫 §10.1**（不得沿用本文的數字當作「已執行」）。

### 1.5 缺口清單（D-01..D-16）

| 編號 | 缺口                                                                                                                                                                                            | 層       | 卡           |
| ---- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ------------ |
| D-01 | `detect_language`／`is_mixed_script`／`candidate_tags` 0 产品呼叫 → 查詢語言與多語提示都沒有訊號來源                                                                                            | L3       | ML-A1、ML-C1 |
| D-02 | `cross_lingual_gate` 0 产品呼叫                                                                                                                                                                 | L3       | ML-A5        |
| D-03 | BCP-47 標籤無正規化：`passes_filter` 字串相等；`language_shard` 對原始位元組 hash                                                                                                               | L2a＋L3  | ML-A2        |
| D-04 | `head_language` 對非 episode item 硬編 `"en"`（`service/mod.rs:2288`）                                                                                                                          | L3       | ML-A3        |
| D-05 | `ukma.language` metadata 0 生產者 → `ShardedVectorStore` 全部落 shard 0；`shard_of` 0 呼叫                                                                                                      | L2a      | ML-C2、ML-C3 |
| D-06 | `retrieval_engine::plan` 0 产品呼叫 → `Strategy::CrossLingual` 從不被規劃                                                                                                                       | L2b      | ML-C1        |
| D-07 | `document.search.languages` 已宣告但實作不讀（靜默 no-op）                                                                                                                                      | L0＋L3   | ML-D1        |
| D-08 | `document.search` 只做 `split_whitespace`＋`to_ascii_lowercase`＋`contains`（無 Unicode fold）                                                                                                  | L3       | ML-B3        |
| D-09 | `code-intelligence` 符號搜尋用 `to_ascii_lowercase().contains`；`fts5.rs` 0 消費者；CJK 段為單一 token                                                                                          | L3       | ML-B4        |
| D-10 | sqlite／embedded 宣告 `icu-v1`／`cjk-jieba-v1` 但實際是 lowercase＋CJK bigram（名不符實）                                                                                                       | L1＋L2a  | ML-B2        |
| D-11 | postgres 只有 `postgres-simple`（CJK 未分段，RM-E11 已記）                                                                                                                                      | L1       | ML-B5        |
| D-12 | `TranslationCachePort` 0 實作；`translation_cache_warm` 永不可用                                                                                                                                | L3       | ML-A6        |
| D-13 | `UKMA_CJK_ANALYZER` 是 ad-hoc env，不在 `ukma-config`（`UkmaConfigFile` 為 `deny_unknown_fields`）                                                                                              | L2a＋L4  | ML-E1、ML-B1 |
| D-14 | `CjkAnalyzer` 只覆蓋 CJK；非空白分詞語言（泰）無分析器（誠實界線）                                                                                                                              | L3       | ML-B1        |
| D-15 | 偵測詞彙表只有 5 個拉丁語系語言（en/de/fr/es/pt）                                                                                                                                               | L3       | ML-A4        |
| D-16 | 頻道 report 不在 wire（`memory.search.response.schema.json` 無 `report`）→ 語言訊號只能寫內部報告                                                                                               | 設計約束 | ML-A1、ML-C1 |
| D-17 | 預設 embedding 仍是 qwen3（定案改 `bge-m3-int8`）；`qwen3-embedding-0.6b-int8` 無 manifest 條目（不能 install）；同維度（1024）profile 切換不被 rebuild 條件偵測；README 3 處寫 static-256 預設 | L2b＋L4  | ML-B8        |

---

## 2. 階段總覽與依賴

| 階段 | 卡                                                         | 相依                                                  |
| ---- | ---------------------------------------------------------- | ----------------------------------------------------- |
| 0    | ML-00                                                      | 無                                                    |
| A    | ML-A1..ML-A6（語言訊號）                                   | 全部 ← ML-00                                          |
| B    | ML-B1..ML-B8（分詞與正規化、embedding 模型支援與預設切換） | ML-B1 ← ML-E1（設定入口）；其餘 ← ML-00               |
| C    | ML-C1..ML-C3（策略與分片）                                 | ML-C1 ← ML-A1（script 證據）；ML-C2 ← ML-A2（正規化） |
| D    | ML-D1..ML-D3（契約、能力、文件）                           | ML-D1 ← ML-B3（document 語言）；ML-D3 最後做          |
| E    | ML-E1..ML-E2（設定與表面）                                 | ← ML-00                                               |
| F    | ML-F1..ML-F2（品質閘與驗收）                               | ← A／B／C／D／E                                       |

> **為什麼 `[WIRE]` 沒有擋住任何開頭工作**：本計畫 25 張裡只有三張帶 `[WIRE]` 選項（ML-A2 的前綴匹配、ML-A3 的回應值、ML-A6 的移除 `JobKind`），三張都有**無 wire 退路**（守則：未核准前改用無 wire 選項，不 blocked）。

---

## 3. 階段 0 — 前置

### ML-00 多語盤點腳本常設化（`scripts/audit/lang_coverage.py`）＋基線重測

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **標記**：無（Python 只做靜態量測，§12 第 9 條）。
- **做法**：
  1. 新增 `scripts/audit/lang_coverage.py`（`ROOT` 由 `__file__` 推導，與既有腳本一致；只讀不寫）。輸出五張表：
     - **T1 語言符號的呼叫點**：`detect_language`・`is_mixed_script`・`candidate_tags`・`cross_lingual_gate`・`shard_of`・`language_shard`・`LANGUAGE_METADATA_KEY`；用 `find_callers.py` 的切法（切在**檔尾** `#[cfg(test)] mod`，見 Optimization 計畫 OP-C4 的修正）排除測試。
     - **T2 wire 語言欄位 × 讀取點**：掃 `contracts/schema/v1/*.request.schema.json` 與 `contracts/mcp/tools/*.input.schema.json` 的 `language`／`languages`／`language_hint`，印 op、型別、是否 required；再以欄位名 grep 實作檔是否有讀取（有／無）。
     - **T3 analyzer 宣告 × 實際 tokenizer**：所有 `fulltext_analyzers` 宣告點 → 對應 tokenizer 檔（對照表寫在腳本常數，人工維護、週期核對）。
     - **T4 語言相關設定**：`UKMA_*`（`UKMA_CJK_ANALYZER`、`UKMA_EMBED_*`、`UKMA_RERANKER_*`）是否出現在 `ukma-config` 的 env 對照表；`UkmaConfigFile` 的 section 清單是否有 `language`。
     - **T5 摘要**：每張表的一行計數（餵 §10.1 的基線列）。
  2. 在 `scripts/audit/README.md` 補一列（輸出的五張表與限制）。
  3. 重測並把**當次輸出**寫進 §10.1：四道閘門 ＋ `layer_graph.py`／`lock_poison.py`／`dead_public.py`。
- **檢核**：`python scripts\audit\lang_coverage.py` → exit 0 且五張表齊；四道閘門當次輸出（測試需含 `0 failed`）。
- **完成定義**：腳本在版控、README 有一列、§10.1 有當次數字。

---

## 4. 階段 A — 語言訊號（memory-domain，L3）

### ML-A1 查詢語言的偵測接線（`detect_language`）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/language.rs:293`（偵測，0 產品呼叫）；`language.rs:141,155`（`is_mixed_script`／`candidate_tags`，0 產品呼叫）；`language.rs:175`（`DetectionBasis`）；`search.rs:245`（`passes_filter`）；`service/search_ops.rs:974`（查詢 tokenize）、`:1189`／`:1764`（偏好）。
- **標記**：`[BEHAV]`（排序與 report 內容會變；無 wire 欄位／型別／錯誤碼變更）。
- **先決動作**：讀 `search_ops.rs` 的 `memory.search` 入口與 `rerank_and_fuse` 的 `effective_lang` 用法，確認 `query.language=None` 時目前的 `effective_lang` 只來自 `preferred`。
- **做法**：
  1. 在 `memory.search` 與 `memory.rule_search` 的文字臂算 `let detected = language::detect_language(query_text)`。
  2. **只有「已決定」的偵測可當查詢語言**：`basis != Undetermined` **且** `tag` 不以 `und-` 開頭（vocabulary 決定者；kana→`ja`／Hangul→`ko`）。它是 `effective_lang` 的**次選**（僅當 `query.language` 為 `None`），排在 `query.language` 之後、語料偏好之前。
  3. `und-*`（`und-Hans`／`und-Cyrl`／`und-Arab`／`und-Latn`）**永不**當 `effective_lang`（否則 zh 記錄會被判成 `Other`：`lang` 係數 0.425 ＋ 跨語言 trust 0.855，是負向懲罰）——它只餵 ML-C1 的 `multilingual`。
  4. `ChannelReport.defaults` 加一條：`("query_language", "declared|detected:<tag>/<basis>|preference|none")`。
  5. 測試：正向（`language=None`、英文查詢、`en` 記錄 → 拿 `Same`）；負向（純漢字查詢 → `und-Hans` → 不啟用 effective_lang、`zh-Hant` 記錄不扣分）；邊界（空／數字查詢 → `undetermined`）；失敗路徑（`language=Some("zz")` 的行為與現行完全相同）；版本（偵測表改動不改變 `DetectionBasis` 的序列化字串）。
- **檢核**：`cargo test -p memory-domain --lib language`、`cargo test -p memory-domain --lib search`、`cargo test -p memory-domain --test p6_matrix`；若既有釘樁因新排序變紅 → 逐條檢視理由並寫 §10 備註，**不得**直接改斷言掩蓋。
- **完成定義**：偵測是唯一新增訊號、只有 decided 生效、五路徑測試齊。

### ML-A2 BCP-47 標籤正規化（無 wire 部分）＋ 前綴匹配（`[WIRE]` 選項）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/search.rs:245`（`if &document.language != language { return false; }`）；`storage-ports/src/sharding.rs:50-62`（FNV-1a over raw bytes）；`storage-router/src/lib.rs:120`。
- **先決動作**：無。
- **做法（本卡的主要交付，無 wire）**：
  1. 在 `storage-ports`（L2a）新增 `normalize_language_tag(&str) -> String`：trim、lowercase、`_`→`-`；空字串 → 空；不改子標籤順序（`zh-Hant` → `zh-hant`）。
  2. `language_shard` 先正規化再 hash（現下**沒有資料生產者**，無遷移成本，見 ML-C2）；`storage-router` 的呼叫點自動受惠。
  3. `memory-domain` 的 `passes_filter` 兩側正規化後比較；`memory.search` 的 `language` 篩選因此對 `zh-Hant`／`zh-hant`／`zh_hant` 一視同仁。
  4. 測試：正（三種寫法同 shard、同 filter）、負（不同主語言不匹配）、失敗（空字串不匹配任何記錄）、版本（正規化不改 tag 的語意子標籤）。
- **`[WIRE]` 選項（前綴匹配：查詢 `zh` 命中 `zh-Hant`）**：會擴大 `language` 篩選的命中集合（已宣告欄位的語義）→ **需先核准**；未核准前不做，在 §10.2 記「待核准」。
- **檢核**：`cargo test -p storage-ports --lib sharding`、`cargo test -p storage-router`、`cargo test -p memory-domain --lib search`。

### ML-A3 `head_language` 的 `"en"` 預設（`[WIRE]`：回應值）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/service/mod.rs:2288-2293`（非 episode item → `"en"`）；呼叫者：`service/mod.rs:1774`、`service/search_ops.rs:1173,1430`、`service/skills.rs:861,908`、`service/knowledge.rs:121`；偏好計數 `search_ops.rs:1774`（只跳空字串）。
- **先決動作**：查 `memory.search` 回應 item 的 `language` 是否同源（`view(...)` 投影）→
  - 若同源：回應值由 `"en"` 變 `"und"` → **`[WIRE]`**；
  - 若 view 另有來源：只是內部排序修正 → `[BEHAV]`。
- **選項 A（`[WIRE]`，建議）**：`"en"` → `"und"`；排序上 `und` 是「未知」：不拿 `Same`、不拿 `Other`（乘 1.0）、不投偏好票（`confident_corpus_language_preference` 同時跳過 `und`）。
- **選項 B（無 wire 退路）**：維持 `"en"`，在 §12 記為已知偏離（非 episode 記錄的語言會被誤當英文）。
- **測試（選項 A）**：正（`und` 記錄在 en 查詢不拿 `Same`）、負（en 偏好計數不含 `und`）、失敗（`und` 記錄在 zh 查詢不拿 `Other` 懲罰）。
- **檢核**：`cargo test -p memory-domain`；`cargo run -q -p ukma-contract-check`（fixture 為靜態，不受影響）。

### ML-A4 偵測詞彙表擴充（誠實界線內）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/language.rs:209-241`（5 張 stopword 表＋`VOCABULARY_LANGUAGES`）、`:244-246`（`MIN_VOCABULARY_HITS=2`、`MIN_VOCABULARY_RATE=0.2`）。
- **做法**：
  1. 由 5 語擴到 12 語（新增 it／nl／sv／pl／tr／id／vi，各 20–30 個高鑑別 stopword；**不得與既有語表重複**，重複詞會製造平手而放棄偵測）。
  2. 維持閾值與「唯一最大，平手即放棄」；`DetectionBasis` 三個值不變。
  3. 測試：每語 1 正例（≥2 hits、≥0.2 rate、獨占）、1 負例（1 hit → `undetermined`）、1 平手例（兩語同 hits → `undetermined`）、既有的 5 語測試全部保持綠。
  4. §12 記：無 stopword 表的語言維持候選、**不猜**（zh／泰＝script 候選 `und-*`；ja／ko 由 script 層決定為 `ja`／`ko`，非 stopword）；越南語 stopword 表已隨 ML-A4 建立（`VOCABULARY_VI`）——ML-B7 結案為 fold-only，未新增語言表。
- **檢核**：`cargo test -p memory-domain --lib language`。

### ML-A5 跨語言合併閘（`cross_lingual_gate`）接線

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/language.rs:405`（`cross_lingual_gate`，0 產品呼叫）；`memory-domain/src/facts.rs`；`service/` 的 `find_conflicts`／`propose_fact`。
- **先決動作**：讀 `facts.rs` 與 `service/` 的 canonical concept 相遇路徑，確認是否已有等價條件（若有 → 抽成呼叫共用 gate；若無 → 新規則）。
- **做法**：
  1. 在「同一 canonical concept、不同 language」的事實相遇處呼叫 `cross_lingual_gate(entity_match, calibrated_similarity, qualifiers_compatible, provenance_valid)`。
  2. `merge_allowed == false` → **不靜默覆蓋**：走既有衝突回報（`find_conflicts`）或拒絕合併；**不得新增錯誤碼**（錯誤碼集封閉 53 碼）；若必須新碼 → `[WIRE]`。
  3. 測試：擴充 `crates/ukma-integration/tests/multilingual_e2e.rs`（相容 → 合併；不相容 → 衝突；provenance 無效 → 拒絕；同語言路徑維持 1.0 不經 gate）。
- **標記**：`[BEHAV]`（`find_conflicts` 的命中集合可能改變，須寫 §10 備註）。
- **檢核**：`cargo test -p ukma-integration --test multilingual_e2e`、`cargo test -p memory-domain`。

### ML-A6 `TranslationCachePort` 實作 ＋ `translation_cache_warm` 可用

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/service/mod.rs:87`（trait）、`:946`（`with_translation_cache`）；`service/maintenance.rs:70-94`；`language.rs` 的 `TranslationCacheKey::cache_key()`／`is_fresh`（TTL 24h）；`service/governance.rs`（`review_extraction` 接受的 translations）。
- **選項 A（本卡預設，無 wire）**：
  1. 在 `memory-domain` 新增 in-process TTL 實作（`TranslationCacheKey` 為鍵、`acl_scope`＝ `tenant␟project` 隔離、24h TTL）。
  2. `ukma-composition` 的服務組裝呼叫 `with_translation_cache(...)` → `JobKind::TranslationCacheWarm` 變成 available。
  3. `translation_cache_warm` 的行為：用「已核准譯本」預熱（不是翻譯、不呼叫 LLM）。
  4. 測試：正（命中不回源）／負（不同 `acl_scope` 不共用）／過期（`is_fresh`）／版本（`translator_version` 不同不共用）／失敗（儲存錯誤 → named error）。
  5. **棘輪反轉**：OP-C1 的釘樁測試（`translation_cache_warm_is_unavailable_for_want_of_an_implementation`）必須改成正向；這是「棘輪編碼舊限制」的預期修正，寫進 §10 備註。
- **選項 B（`[WIRE]`）**：移除 `JobKind::TranslationCacheWarm`（job kind 集合）→ 需核准。
- **檢核**：`cargo test -p memory-domain --test maintenance`、`cargo test -p ukma-composition`。

---

## 5. 階段 B — 分詞與正規化（L1／L2）

### ML-B1 `CjkAnalyzer` 泛化 ＋ jieba 預設（`[BEHAV]`）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`memory-domain/src/search.rs:95`（trait）、`:126`（`tokenize_with`）；`memory-domain/src/index.rs:97-99,140,276,300-302`；`ukma-composition/src/cjk.rs:31`；`attach.rs:311-324`（env 閘）；`ukma-composition/Cargo.toml:46`（`jieba-rs 0.7`，已在 workspace）。
- **做法**：
  1. `CjkAnalyzer` **不改既有方法簽名**，只新增帶預設實作的方法：`fn name(&self) -> &'static str { "cjk" }`、`fn version(&self) -> &'static str { "v1" }`（不破既有實作）。
  2. 分析器由 `[language] analyzer`（ML-E1）決定；`UKMA_CJK_ANALYZER` 保留為覆寫。
  3. `ChannelReport.defaults` 記 `("tokenizer", "cjk-jieba-v1"|"cjk-char")`。
  4. 預設值：**預設 `jieba`**（`[BEHAV]`：索引 token 化改變 → 首次 rebuild 全量 re-tokenize；舊索引在 rebuild 前維持舊 token）。
  5. 誠實界線（D-14）：泰語等非空白分詞語言**不**假裝有分析器；在 §12 記錄。
- **檢核**：`cargo test -p memory-domain --lib search`、`cargo test -p ukma-composition`（既有 `the_cjk_analyzer_wires_into_service_retrieval_end_to_end` 須綠）。

### ML-B2 FTS analyzer 宣告誠實化（`icu-v1`／`cjk-jieba-v1` vs 實際 bigram）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`storage-ports/src/testing.rs:357-382`（實際 tokenizer：lowercase＋CJK 2-gram）、`:517`（`analyzers()`）；`adapters/sqlite/src/lib.rs:494`、`fts_store.rs:242`；`adapters/mysql/src/lib.rs:1005`。
- **先決動作**：查 `AdapterCapabilities.fulltext_analyzers` 是否有 wire 消費端（ML-00 T3）→ 決定是否 `[WIRE]`。
- **做法**：
  1. 若無 wire 消費：把宣告改成描述真實行為的 id（例：`unicode-lower-v1`、`cjk-bigram-v1`），並把 `InMemoryFullText` 的註解對齊；`cjk-jieba-v1` 只有在真的接 jieba（另案，需把 jieba 下沉到 adapter）才能用。
  2. 若有 wire 消費：先 `[WIRE]` 核准；未核准則維持舊 id，但把「名不符實」寫進 capability 註記 ＋ §12。
  3. 測試：`storage-ports` 的 `analyzers()` 斷言與文件化 tokenizer 一致；`port_contract.rs` 的 analyzer 隔離測試保持綠。
- **檢核**：`cargo test -p storage-ports`、`cargo test -p ukma-adapter-sqlite`。

### ML-B3 `document-intelligence` 搜尋正規化（Unicode 小寫）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`document-intelligence/src/service/search.rs:20-30`（`split_whitespace().map(to_ascii_lowercase)` ＋ `lower.contains(term)`）。
- **做法**：
  1. `to_ascii_lowercase()` → `to_lowercase()`（Unicode）。
  2. 測試：德文 `Ä`／`ä`、土耳其 `İ`、日文/中文子字串、英文多詞；負向（不相干詞 → 0 hit）；失敗（空 query → 既有 `INVALID_ARGUMENT` 不變）。
  3. 是否改用共用 tokenizer（L2a）→ 是 `[ARCH]` 決定（tokenizer 目前有 3 份：`memory-domain`、`code-intelligence`、`InMemoryFullText`）；本卡只做 Unicode 小寫，抽共用另案（§12）。
- **檢核**：`cargo test -p document-intelligence`。

### ML-B4 `code-intelligence` 的 Unicode 與 CJK（符號搜尋／FTS5 定位）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`code-intelligence/src/service/symbols.rs:39-40`（`to_ascii_lowercase().contains`）；`code-intelligence/src/search.rs:56`（tokenizer，CJK 整段一 token）、`:103`（`tokenize_with(policy)`）；`code-intelligence/src/fts5.rs:276-280`（`unicode61`）、`:339`（`SEARCH_SQL`）——**0 產品消費者**。
- **做法**：
  1. `symbols.rs` 的比對改 `to_lowercase()`。
  2. `search::tokenize` 對 CJK run 補 2-gram（與 `InMemoryFullText` 同法），並在註解標明代價（token 數上升）。
  3. `fts5.rs` 決策：要嘛接上符號搜尋（可能改排序 → `[BEHAV]`），要嘛寫 §12 具名偏離（現況＝模組有測試、無產品呼叫）。
- **檢核**：`cargo test -p code-intelligence`。

### ML-B5 postgres 的 CJK（不需 `zhparser` 的選項）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`adapters/postgres/src/lib.rs:843-870`（`simple` 不分 CJK 的註記）、`:1167`（只宣告 `postgres-simple`）；`tests/canonical_contract.rs:280`。
- **選項 A（本卡預設）**：adapter 端分段：
  1. index 時另存 `search_text`（bigram 分段後的文字）—— 新欄位需 `ALTER TABLE ... ADD COLUMN IF NOT EXISTS` ＋ 回填；
  2. search 時 `to_tsvector('simple', search_text)` 對 `plainto_tsquery('simple', segmented_query)`；
  3. 新增 analyzer id（例 `postgres-simple-cjk-bigram-v1`），`postgres-simple` 保留。
- **選項 B（無變更）**：維持現況，§12 記錄為已知限制（live DB 本機無法驗，見 §12 第 12 條）。
- **檢核**：分段為純函式 → `cargo test -p ukma-adapter-postgres --lib`；live 路徑標「未執行」。

### ML-B6 mysql ngram 的行為註記

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`adapters/mysql/src/lib.rs:159`（`FULLTEXT ... WITH PARSER ngram`）、`:1005`（`ngram-v1`）。
- **做法**：補 capability 註記（2-gram 對 CJK 是有效分詞；對拉丁會切成 2 字片，recall 高精確低）；不需 DB 的測試（analyzer id 宣告、query 組裝）補齊。
- **檢核**：`cargo test -p ukma-adapter-mysql`（無 DB 部分）。

### ML-B7（可選）diacritic fold（bounded，不新增依賴）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **缺口**：拉丁語系帶變音符號（德/法/西/葡/土耳其/越南）查詢與索引不一致。
- **做法**：L2a 共用 fold 表（只處理不會造成語言語義衝突的字元；土耳其 `İ`/`i` 需用 Unicode 小寫規則，不自創）；預設關，`[language] folding` 開啟。
- **先決動作**：量有／無 fold 的差異（正例：`café` 查 `cafe`；負例：不得把不同意義的詞合併）。
- **檢核**：L2a 單元測試。

### ML-B8 `bge-m3-int8` 與 `qwen3-embedding-0.6b-int8` 並行支援（預設 `bge-m3-int8`）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **定案（2027-01-01，使用者決定）**：兩者都是**一等支援**（都可選、都可 `ukma model install`）；**預設使用 `bge-m3-int8`**；`qwen3-embedding-0.6b-int8` 保留為可選（1024d、LastToken pooling）。兩者可在同一部署**共存**（不同 `profile_id` 分區），但 `MemoryService` 一次只有一個活躍的 `embedding_profile` → 切換即重建（第 5、6 點）。
- **缺口**：目前預設是 `qwen3-embedding-0.6b-int8`（`EmbeddingModel::DEFAULT`）；`qwen3-embedding-0.6b-int8` **沒有** `models/manifest.json` 條目（`ukma model install` 找不到 → 目前只有 `bge-m3-int8`／`static-code` 可 install）；**同維度（1024）模型切換**不被 `rebuild_index` 的 dimension-only 條件偵測；預設值在程式碼、文案、README 三處不一致（README 3 處還寫 `static-256` 預設）。
- **錨點**：
  - 預設：`EmbeddingModel::DEFAULT = Qwen3Embedding06bInt8`（`embedding-engine/src/lib.rs:412`）、`impl Default`（`:485-493`）、測試 `:948-967`；`embedding-engine/tests/model_registry_e2e.rs:153`。
  - 文案：`ukma-cli/src/lib.rs:272-274,407,422-433`、`usage.rs:124-127`；CLI 預設測試 `ukma-cli/src/lib.rs:1300-1316`；`ukma-cli/src/commands/parse.rs:274`（可選清單）。
  - 兩模型：`lib.rs:404-405`（`BgeM3Int8`）、`:462`（profile ids：`bge-m3-int8-1024`／`qwen3-embedding-0.6b-int8-1024`）、`:474`（兩者都 1024d）、`:479`（`requires_onnx()`）；pooling：`ukma-composition/src/attach.rs:302`（BgeM3 Mean/8192）與 `ukma-cli/src/lib.rs:474-486`（Qwen3 LastToken/8192）。
  - 資產：`models/manifest.json` 只有 `bge-m3-int8`（embedding）與 `static-code`（static）——**無 `qwen3-embedding-0.6b-int8` 條目**；`install` 以 manifest name 查找（`ukma-cli/src/setup/model.rs:204-210`）。
  - 設定：`[embedding] model`（`ukma-config/src/lib.rs:185-204`）；`attach_embedder` 未設 model → 直接回未改動的 service（`ukma-composition/src/attach.rs:139` 起，`let Some(model) = … else { return Ok(service) }`）。
  - 同維度切換：`rebuild_index`（`service/mod.rs:1292-1300`）、`MemoryIndex::with_vectors`（`index.rs:151-170`）、port 對異 `profile_id` 回 `MODEL_PROFILE_MISMATCH`（`onnx_runtime/embedder.rs:116`、`static_model.rs:467`）。
  - README 預設敘述：`README.md:624,882,1019`（三處都寫 `static-256` 預設）。
- **做法**：
  1. **改預設**：`EmbeddingModel::DEFAULT` → `BgeM3Int8`（`lib.rs:412`）並同步 `impl Default`；同步 4 處文案（`ukma-cli/src/lib.rs:272-274,407,422-433`、`usage.rs:124-127`）；同步 3 處 README（`README.md:624,882,1019` →「預設 `bge-m3-int8`（1024d，多語）；`qwen3-embedding-0.6b-int8` 可選」）。
  2. **測試反轉／新增**：`lib.rs:948-967` 的 default 測試改為 `DEFAULT == BgeM3Int8`（保留 qwen3 `from_name`／registry 斷言）；`model_registry_e2e.rs:153` 同步；`ukma-cli/src/lib.rs:1300-1316` 改為 bge-m3 並補「顯式 `--embedding-model qwen3-embedding-0.6b-int8` 仍被選中」正向測試。
  3. **`qwen3` 可安裝（manifest 條目）**：`models/manifest.json` 加 `qwen3-embedding-0.6b-int8`（`kind: onnx`、`profile_id: qwen3-embedding-0.6b-int8-1024`、`dimension: 1024`、`pooling: last_token`、`max_len: 8192`）。**先決**：取得 qwen3 ONNX 的 pinned sha256（`install` fail-closed：無 pin 不網路下載）；若暫時不可 pin → 條目 `url` 空、`sha256` 空，只能 `--from <dir>` 離線安裝，並在文件寫明。
  4. **composition 的預設語義（`[ARCH]` 決定）**：`[embedding] model` 未設 → 依「預設 `bge-m3-int8`」處理：ledger 已 provision 就接上；未 provision → **保持 lexical-only 並記錄**（預設不是操作者的陳述，不得變成啟動錯誤）。顯式設了 `[embedding] model` 但模型不可載入 → 維持現行 named 啟動錯誤。
  5. **同維度 profile 切換守門**：`rebuild_index` 條件加「`state.index` 的 profile id ≠ `self.embedding_profile`」→ 也重建（`with_vectors`）；測試：`qwen3-embedding-0.6b-int8-1024` ↔ `bge-m3-int8-1024` 切換後 index profile 是新值、查詢 embed 用新 profile id（兩者都 1024d，現行 dimension-only 條件不會重建）。
  6. **舊 profile 的持久向量**：新模型＝新 `profile_id`（`(scope, profile_id)` 分區，`adapters/sqlite/src/vector_store.rs:257-305`）→ 舊 profile 的 `vector_item` **保留**（可換回）；文件寫明「換模型＝新 profile＝要重建索引」，不得靜默刪。
  7. **品質量測（外部器，本機不執行）**：`UKMA_TEST_MODEL=bge-m3`／`qwen3` 跑 `cargo test -p embedding-engine --test real_models`（`tests/real_models.rs:44,51-52` 兩者都有 profile 對照）＋ ML-F1 的多語樣本兩模型對照；**無 ONNX 資產就標「未執行」**（§12 第 12 條）。
  8. **文件**：`docs/UKMA_v0.2.0_Full_Spec.md`／`README.md`／`docs/UKMA_Configuration_Template.md` 寫「預設 `bge-m3-int8`；`qwen3-embedding-0.6b-int8` 可選；兩者 `--embedding-model`／`[embedding] model`／`ukma model install` 皆可」，並加本次換預設的 migration note（既有 qwen3 部署→換模型需重建／re-embed）。
- **標記**：`[BEHAV]`（預設模型改變 → 檢索結果改變）；`[ARCH]`（第 4 點的 composition 預設語義、預設模型選擇）。
- **檢核**：`cargo test -p embedding-engine`、`cargo test -p ukma-cli --lib`、`cargo test -p memory-domain`（第 5 點）、`cargo run -q -p ukma-contract-check`；`ukma model list` 應列 5 個 manifest 條目（原 4 ＋ qwen3）；外部器測試若無資產 → 記錄「未執行」。
- **完成定義**：1–8 落地；兩模型皆可 install 與 select；預設斷言在程式碼／文案／README 三處一致；第 5 點有測試。

---

## 6. 階段 C — 策略規劃與語言分片（L2a）

### ML-C1 `retrieval_engine::plan(QueryHints)` 接線

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`retrieval-engine/src/lib.rs:557-604`（`QueryHints`／`plan`，0 產品呼叫）；`memory-domain/src/service/search_ops.rs:974`、`memory-domain/src/index.rs`（`has_vectors`）。
- **做法**：
  1. 搜尋路徑建 `QueryHints`：`multilingual = is_mixed_script(query)` 或 `candidate_tags(query).len() > 1`（ML-A1 的 script 證據）；`vector_available = state.index.has_vectors() && self.embedder.is_some()`；`bm25_available = true`；`graph_available`／`temporal_available` 由實際 channel 決定；`cross_lingual_available = false`（無實作）。
  2. `plan()` 的 `executed`／`skipped` 併入內部 `ChannelReport`（不新增 wire 欄位）。
  3. 測試：mixed query → `cross_language` 在 `skipped`，理由為 `capability unavailable on the active adapter`；單語 → 理由 `not multilingual`（正／負）。
- **標記**：`[BEHAV]`（report 不在 wire；不改契約）。
- **檢核**：`cargo test -p memory-domain`、`cargo test -p retrieval-engine`。

### ML-C2 `ukma.language` metadata 生產者 → 分片真的生效

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`storage-ports/src/sharding.rs:38`（key）、`:132`（`ShardedVectorStore::upsert` 讀 `metadata.get(LANGUAGE_METADATA_KEY)`）；**無生產者**；`memory-domain/src/index.rs:300-302`（`insert(..., Vec::new())`）；`memory-domain/src/service/namespaces.rs:320`（`ns_metadata` 無語言）；`storage-router/src/lib.rs:115-120`。
- **做法**：
  1. memory-domain 的向量寫入帶上語言 metadata（`ukma.language` = 該 item／namespace 的語言；沒有語言就不帶 → shard 0）。
  2. 補 2-shard 測試：兩個不同 tag 的向量落不同 shard（需先找出一對 hash 到不同 shard 的 tag：用 `language_shard(tag, 2)` 驗證），且 `search` 仍看得到兩者。
  3. 舊資料：目前無生產者 → 資料都在 shard 0；上線後新資料才會分散（**partitioning 只改佈局、不改可見性**：search 是全 shard fan-out）。
- **標記**：`[BEHAV]`（儲存佈局變更）。
- **檢核**：`cargo test -p storage-ports --lib sharding`、`cargo test -p storage-router`、`cargo test -p memory-domain`。

### ML-C3 `shard_of` 的去留

- **狀態**：`done`（2027-01-01，選 (b)：保留並加註記——OP-D3 模式）
- **錨點**：`memory-domain/src/language.rs:43`（0 產品呼叫；注記已加）。
- **做法**：（a）在 report 記 shard accounting（真的用它）；（b）依 OP-D3 的模式保留並加註記；或（c）刪除。建議 (b)（沒有 product 意義的 accounting）。
- **檢核**：`python scripts\audit\dead_public.py`（該符號的行為可解釋）。→ 已跑：`shard_of` **不在** never-referenced 清單（它被自己的 unit test 引用，count ≥2）；註記聲明保留決策與唯一合理消費者（embedder/deployment 問「這個語言會落哪個 shard」）。

---

## 7. 階段 D — 契約、能力與文件（L0）

### ML-D1 `document.search.languages` 的履約（現為靜默 no-op）

- **狀態**：`done`（2027-01-01；**具名偏差**：document 語言＝宣告的 `language_hint`，自動偵測超出本 crate——見 §12.1）
- **錨點**：`document-intelligence/src/domain.rs:855`（`languages: Vec<String>`，「Restrict to these languages」）；`contracts/mcp/tools/ukma_document_search_v1.input.schema.json:143`；`document-intelligence/src/service/search.rs`（過濾已實作）。
- **做法**：
  1. document 需要一個自然語言欄位（`DocumentIndex` 目前沒有；只有 markdown code fence 的 `language`，`domain.rs:276`）：在 ingest 以 `language_hint`（優先）或偵測決定，寫入（記憶體 + persistence；persistence 型別若有 `deny_unknown_fields` → 先決查）。
  2. `DocumentService::search`：`languages` 空 → 不過濾；非空 → 正規化（ML-A2 的 `normalize_language_tag`）比對；document 無語言 → 不命中（fail-closed）。
  3. 測試：正（`languages=["zh"]` 只回 zh）／負（不匹配 → 空頁）／失敗（document 無語言 → 不命中，不是全部命中）／授權（既有 `require_scope` 不變）／版本（tag 大小寫不影響）。
- **標記**：無 `[WIRE]`（欄位已存在且已宣告語義，這是履約）。
- **檢核**：`cargo test -p document-intelligence`。

### ML-D2 語言能力的對外可見性（`system.capabilities`）— 先決後決

- **狀態**：`done`（2027-01-01；`[WIRE]` 經使用者指示核准後，依解鎖路徑實作——見 §10.2／§12.1。`system.capabilities` 回應加 `language` 塊：analyzer（接續的 CJK analyzer name/version 或 null＝歷史單字元粒度）、detection_languages（偵測器 decided 集：12 詞彙語言＋ja/ko）、embedding_model（active embedding profile 或 null＝未接 embedder）、multilingual（analyzer 或 fold 啟用）；全部從 MemoryService 執行期事實投影（無新量測）。證據見 §10／§10.1）
- **錨點**：`ukma-mcp/src/handlers/system.rs:205`（`system.capabilities` 回 `domains`／`llm` 等結合物）；`contracts/schema/v1/system.capabilities.response.schema.json`。
- **先決動作**：讀該 response schema 是否為 open／strict（`additionalProperties`）→ 決定是 `[WIRE]` 還是可加欄位。
- **做法**：把「語言能力」做成有內容、可檢核的回報（例：`language: { analyzer: ..., detection_languages: [...], embedding_model: ..., multilingual: bool }`）；若 schema 嚴格 → 需 `[WIRE]` 核准；未核准 → 不做（§12 記）。
- **檢核**：`cargo test -p ukma-mcp`；`cargo run -q -p ukma-contract-check`。

### ML-D3 文件同步（規格／README／設定樣板）

- **狀態**：`done`（2027-01-01；5 份文件＋README 同步——README 誠實邊界兩舊條目更新（TranslationCachePort→ML-A6；postgres CJK→ML-B5）＋多語邊界條目新增；Full_Spec §2.1 註記／§8.4 兩條更新＋八點偏差／§10 三行；Fractal §1.1 三條目＋§11 項目 3；Document spec 檢索條目（ML-D1／B3）；Code spec §4.2（ML-B4）；樣板 ML-E2 已做；**Database spec 無同步點**（scope 為 DBAPI 域非儲存 adapter）；歷史計畫文件不改寫；contract-check 24,975／0（DOC-05 经再生更新））
- **做法**：把本計畫完成的行為寫回：`docs/UKMA_v0.2.0_Full_Spec.md`（§2.1／§8.4／§10）、`docs/Fractal_Memory_Spec.md`（§1.1／§11）、`docs/Document_Intelligence_Spec.md`、`docs/Code_Intelligence_Spec.md`、`docs/Database_Intelligence_Spec.md`（若 ML-B5 落地）、`README.md`（誠實邊界／目前狀態）、`docs/UKMA_Configuration_Template.md`（ML-E1 的 `[language]`）。
- **檢核**：四道閘門 ＋ grep 前後對照（舊敘述不得殘留）。

---

## 8. 階段 E — 設定與表面（L4／L5）

### ML-E1 `ukma-config` 的 `[language]` section（＋ env 對照）

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **錨點**：`crates/ukma-config/src/lib.rs:75-103`（`UkmaConfigFile`，**`deny_unknown_fields`** → 新增 section 必須同步型別）、`:312-361`（env 對照 macro）、`:1118`（env 名單）；`ukma-composition/src/attach.rs:311-324`（目前直接讀 env）。
- **做法**：
  1. 新增 `LanguageFile`／`LanguageSettings` section：`analyzer`（`jieba`|`none`|`char`）、`folding`（ML-B7，預設 off）、`cross_lingual_expansion`（保留位，本計畫不開）、`detection`（可選開關）。
  2. 環境變數對照：`UKMA_CJK_ANALYZER` 仍在（向後相容），映射到 `language.analyzer`。
  3. `attach_cjk_analyzer` 改讀 `ukma_config::load()`，env 為覆寫。
  4. 測試：設定檔缺 section → 預設；設了非法值 → named 啟動錯誤（不靜默降級）；env 覆寫生效；往返序列化。
- **檢核**：`cargo test -p ukma-config`、`cargo test -p ukma-composition`。

### ML-E2 `config.*` 與 CLI 的語言設定投影

- **狀態**：`done`（2027-01-01；先決檢查：wire schema 為嚴格 whitelist（13 區段、`additionalProperties: false`、hand-written 無產生器）→ **工件不改**（`[WIRE]` 未核准）；投影落非 wire／執行期表面：CLI `config show`＋樣板第 14 區段＋`config_set` 執行期合併履約檔案格式既有的 `language` 區段；`config.get` 不投影 `language`——具名偏差，見 §12.1）
- **先決動作**：查 `config.get`／`config.set`／`ukma config show` 的 section 清單是否為 whitelist（若是 → 要把 `language` 加進 whitelist，否則使用者看不到新設定）。
- **做法**：把 `[language]` 投影進 `config.get`／`ukma config show`／樣板；測試：`config.get` 有 `language`、`config.set` 拒絕未知鍵。
- **檢核**：`cargo test -p ukma-mcp`（`tests/config_ops.rs`）、`cargo test -p ukma-cli`。

---

## 9. 階段 F — 品質閘與驗收

### ML-F1 多語 E2E 與品質閘

- **狀態**：`done`（2027-01-01；script 對 7 組＋analyzer 實測對比＋重建決定性；`multilingual_e2e` 6 passed／0 failed；結果寫進 §10.1）
- **錨點**：`crates/ukma-integration/tests/multilingual_e2e.rs`（MEM-006／FO-005，zh／en／ja）。
- **做法**：
  1. 每個已支援 script 一組（zh-Hant、ja、ko、de、ar、ru、th）；斷言「同語言查詢命中」與「無翻譯時跨語言查詢**不**命中（誠實）」。
  2. analyzer 開／關對照（ML-B1 的 `[BEHAV]` 證據）。
  3. 索引重建的決定性（同一 analyzer 版本，重跑 token 一致）。
  4. 把結果寫進 §10.1。
- **檢核**：`cargo test -p ukma-integration --test multilingual_e2e`。

### ML-F2 全量驗收與基線對比

- **狀態**：`done`（2027-01-01；證據與偏差見 §10）
- **做法**：跑四道閘門 ＋ `lang_coverage.py` ＋ `layer_graph.py`／`lock_poison.py`／`dead_public.py`；與 ML-00 的基線比：測試組數不得下降、contract-check checks 不得下降、layer violations 仍為 0、lock poison 仍為 0。
- **檢核**：把當次輸出貼進 §10.1（收尾列）。

---

## 10. 檢查點日誌（續接的唯一狀態源）

| 任務  | 狀態   | 日期       | 證據（命令 ＋ 結果摘要）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 備註                                                                                                                                                                                                                                                                                                                           |
| ----- | ------ | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| ML-00 | `done` | 2027-01-01 | `scripts/audit/lang_coverage.py` 五張表齊；fmt exit 0；layer_graph 45 crate／204 邊／VIOLATIONS 0；lock_poison 0/0；contract-check 24,975／0                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | 基線見 §10.1                                                                                                                                                                                                                                                                                                                   |
| ML-A1 | `done` | 2027-01-01 | `cargo test -p memory-domain --lib` 332→338 passed；`--test p5_contracts` 24、`--test p6_matrix` 14                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | `decided_query_language` 接進搜尋路徑                                                                                                                                                                                                                                                                                          |
| ML-A2 | `done` | 2027-01-01 | `cargo test -p storage-ports --lib sharding` 14 passed；`--lib language_filter` 3 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 只做浅正規化（trim/lower/`_`→`-`）；前綴匹配是 `[WIRE]` 未核准                                                                                                                                                                                                                                                                 |
| ML-A3 | `done` | 2027-01-01 | 無程式碼變更；决策見 §12                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 採非 wire 選項 B（保留 `"en"`），`"en"`→`"und"` 是 `[WIRE]` 未核准                                                                                                                                                                                                                                                             |
| ML-A4 | `done` | 2027-01-01 | `cargo test -p memory-domain --lib` 332 passed；`language` 19、`search::tests` 24                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | `detected` 驅動 trust 乘積；未決定不改排序                                                                                                                                                                                                                                                                                     |
| ML-A5 | `done` | 2027-01-01 | `cargo test -p memory-domain` 40 組／666 passed（7 個新 unit tests）；`--test multilingual_e2e` 3 passed（新 `ml_a5_...`）；`-p ukma-integration -p ukma-mcp` 82 組／0 failed；clippy／fmt 0；contract-check 24,975／0                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | `[BEHAV]`：`find_conflicts` 跨語言命中集改變（見 §12.1）；gate 接進 `find_conflicts`＋Calibrate                                                                                                                                                                                                                                |
| ML-A6 | `done` | 2027-01-01 | `cargo test -p memory-domain --lib translation_cache` 7 passed；`--test maintenance` 9 passed；`--lib` 338；`-p ukma-composition` 52+1+1+2                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | `InMemoryTranslationCache`＋`review_extraction` 餵入；OP-C1 釘樁測試轉正向                                                                                                                                                                                                                                                     |
| ML-B1 | `done` | 2027-01-01 | `cargo test -p ukma-composition` 52+1+1+2 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | `CjkAnalyzer` 加 `name()`/`version()` 預設方法；jieba 命名 `cjk-jieba`/`v1`                                                                                                                                                                                                                                                    |
| ML-B2 | `done` | 2027-01-01 | 先決檢查：`fulltext_analyzers` 無 wire 消費端（schema `capabilities` 為 free-form、`system.capabilities` 不輸出）→ 採選項 1；`cargo test -p storage-ports -p ukma-adapter-sqlite -p ukma-adapter-embedded -p storage-router -p memory-domain -p ukma-composition -p ukma-adapter-mysql -p ukma-adapter-postgres` 71 組／0 failed；contract-check 24,975／0；lang_coverage T3 新表；clippy／fmt 0                                                                                                                                                                                                                                                                                                                                                                                                  | 宣告 `icu-v1`／`cjk-jieba-v1` → `unicode-lower-v1`／`cjk-bigram-v1`（與實際行為一致）；呼叫端 namespace 標籤保留；ml002 測試 id 不變（見 §12.1）                                                                                                                                                                               |
| ML-B3 | `done` | 2027-01-01 | `cargo test -p document-intelligence --test dapi_matrix` 26 passed（含 `ml_b3_...`）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | `to_ascii_lowercase`→`to_lowercase`（Unicode）                                                                                                                                                                                                                                                                                 |
| ML-B4 | `done` | 2027-01-01 | `cargo test -p code-intelligence --lib search` 15 passed；`--test capi_matrix ml_b4` 1 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | `symbols.rs` Unicode 小寫；`tokenize`/`tokenize_raw` 補 CJK bigram                                                                                                                                                                                                                                                             |
| ML-B5 | `done` | 2027-01-01 | 選項 A 落地：`segment_cjk` 純函式（index 時分段存 `search_text`，ALTER TABLE ADD COLUMN IF NOT EXISTS ＋ connect 時回填）；search 在 `postgres-simple-cjk-bigram-v1` 下用分段查詢；`cargo test -p ukma-adapter-postgres` 3 組／18 passed（4 unit ＋ 14 contract；live 路徑 skip 如設計）；fmt／clippy 0；architecture 棘輪 8 passed（lib.rs 1,499 行 < 2,000）                                                                                                                                                                                                                                                                                                                                                                                                                                    | RM-E11 釘樁斷言反轉（now 宣告雙 id）；field 於 CJK analyzer 不套用＝具名偏差；live 路徑未執行（§12 規則 12，見 §12.1）                                                                                                                                                                                                         |
| ML-B6 | `done` | 2027-01-01 | capability 註記（ngram 2-gram：CJK 有效分詞；拉丁切 2 字片→recall 高精確低；短於 n-gram 的查詢無法命中）；`search_sql` 抽成純函式＋無 DB 測試；`cargo test -p ukma-adapter-mysql` 3 組／17 passed（2 unit＋15 contract）；fmt／clippy 0；lang_coverage T3 ngram 註記更新                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 純註記＋測試，無行為變更（無 `[BEHAV]`）                                                                                                                                                                                                                                                                                       |
| ML-B7 | `done` | 2027-01-01 | L2a fold 表 `storage-ports/src/fold.rs`（保守表：Latin-1＋越南 ăơư＋土耳其 ğş＋中歐 caron；排除 å æ ø đ ł ð þ ß、鼻音 ogonek、土耳其 ı/İ）；`cargo test -p storage-ports` fold 6 tests passed；接線＝memory-domain index（`upsert`/`set_rank_fields`/`rebuild`）＋查詢（`search_ops` 單/多）＋composition `attach_diacritic_fold`＋`[language] folding`（default off）；`--test fold_search` 4 passed；composition attach test 1 passed；clippy/fmt 0；contract-check 24,975/0                                                                                                                                                                                                                                                                                                                    | `[BEHAV]` 僅明確啟用時（default off＝零行為變更）；fold≠transliteration（Schönbrunn→schonbrunn，非 schoenbrunn——測試釘住）；ratchet：`service/mod.rs` 2,925（extend +25）＋`ukma-composition/src/lib.rs` 2,023（新 entry）extend                                                                                               |
| ML-B8 | `done` | 2027-01-01 | `cargo test -p embedding-engine` 45+6+5+8 passed；`-p ukma-cli --lib` 166 passed；`-p memory-domain --test retrieval_v2` 8 passed（含 `ml_b8_...`）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | 預設 `bge-m3-int8`；qwen3 可選＋manifest 條目（離線-only）；同維度 profile 切換守門                                                                                                                                                                                                                                            |
| ML-C1 | `done` | 2027-01-01 | `cargo test -p memory-domain --test retrieval_v2` 8 passed（含 `ml_c1_...`）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | `plan(QueryHints)` 接進搜尋路徑；skipped 併入內部 `ChannelReport`（無 wire 欄位）                                                                                                                                                                                                                                              |
| ML-C2 | `done` | 2027-01-01 | 生產者落地：`NamespaceResource.language`（僅 decided 偵測）＋`ns_metadata` 帶 `ukma.language`＋write/move/copy 承載；`cargo test -p memory-domain --test namespace_language_shard` 4 passed；`cargo test -p storage-ports --lib sharding` 15 passed（新 2-shard 測試，tag 對以 `language_shard` 驗證非假設）；全量 `-p storage-ports -p memory-domain -p storage-router` 51 組/777 passed/0 failed；clippy 0（5 crates）；contract-check 24,975/0                                                                                                                                                                                                                                                                                                                                                 | `[BEHAV]` 儲存佈局：有 vector port 的部署向量現在真正依語言分片（前：全落 shard 0，生產者 0）；誠實規則＝und-\*/undetermined→無 key→shard 0；language 為 derived（move/copy 承載、不重偵測）；ratchet：`namespaces.rs` 2,350＋`mod.rs` 2,933 extend                                                                            |
| ML-C3 | `done` | 2027-01-01 | 選 (b)：`shard_of` 保留並加註記（OP-D3 模式——註記顯式聲明保留決策與合理消費者）；`python scripts\audit\dead_public.py` 實跑：`shard_of` **不在** never-referenced 清單（被自己的 unit test 引用，count ≥2；memory-domain 仍是既有 4 項）；`cargo check -p memory-domain` 綠                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | 純註記，無行為變更（無 `[BEHAV]`）；錨點更新為 `language.rs:43`                                                                                                                                                                                                                                                                |
| ML-D1 | `done` | 2027-01-01 | `document.search.languages` 從 no-op 變真過濾：`service/search.rs` 以 `normalize_language_tag`（ML-A2 浅正規化）比對 document 的 `language_hint`；無 hint→fail-closed（不命中，非全部命中）；空 `languages`＝no-op；`cargo test -p document-intelligence --test dapi_matrix ml_d1` 1 passed；全量 15 組/149 passed/0 failed；fmt／clippy 0                                                                                                                                                                                                                                                                                                                                                                                                                                                        | 無 `[WIRE]`（欄位已存在且已宣告語義，這是履約）；**具名偏差**：document 語言＝呼叫端宣告的 `language_hint`（自動偵測超出本 crate——無偵測器＋「不猜」原則，§12.1）；比對＝正規化後精確匹配（前綴匹配是 ML-A2 的 `[WIRE]` 偏差，`zh` 不比對 `zh-Hant`）                                                                          |
| ML-D2 | `done` | 2027-01-01 | `[WIRE]` 經使用者指示（「請修正」）核准後實作：`system.capabilities` 回應加 `language` 塊（analyzer name/version 或 null、detection*languages decided 集、embedding_model active profile 或 null、multilingual bool）——全部從 MemoryService 執行期事實投影（無新量測）。`memory-domain`：`detection_languages()`＋`cjk_analyzer()`／`embedding_model()` 探针；`ukma-mcp`：`language_capability` helper（mod.rs）＋handler 投影；schema `data.properties` 加 `language`（additive、未入 `data.required`）。檢核：`cargo test -p ukma-mcp` 25 組／351 passed（含 2 新 `the_capabilities*...`）；`cargo test -p memory-domain`全綠（含`the_decided_language_set...`）；architecture 棘輪 `service/mod.rs` 2933→2953（extend：getters 為服務狀態）；fmt／workspace clippy 0；contract-check 24,975／0 | helper 置 mod.rs（非 system.rs）因 handler god-file 上限 2,000 為硬約束——system.rs 維持 1999 行；`language` 未入 schema `data.required`（pure additive）；見 §12.1                                                                                                                                                             |
| ML-D3 | `done` | 2027-01-01 | README 誠實邊界 2 舊條目更新（TranslationCachePort：0 個產品實作→ML-A6 已實作＋接線；postgres CJK：誠實未實作→ML-B5 adapter 端分段）＋新增多語檢索邊界條目；Full_Spec §8.4 同兩條更新＋多語八點具名偏離條目、§2.1 產物落位註記、§10 三行（fold.rs／language.rs／attach.rs）；Fractal §1.1 三條目（檢索品質鏈：jieba 預設＋fold；使用者訊號譯本：快取接線；語言分片：生產者落地）＋§11 項目 3；Document spec 檢索條目（ML-D1 語言過濾＋ML-B3 Unicode 小寫）；Code spec §4.2 搜尋正規化條目（ML-B4）；樣板 `[language]` 第 14 區段（ML-E2 已做）；grep 後對照：舊敘述（0 個產品實作／誠實未實作／已有路由契約）於 5 份文件零殘留；contract-check 24,975／0（DOC-05 行號 staleness→`gen_contracts.py`＋`cargo fmt` 更新 test-index.json）                                                            | **Database spec 無同步點**：scope 為 DBAPI 域（連線 registry／查詢規劃）非儲存 adapter——ML-B5 屬 `adapters/postgres`，同步點在 README／Full_Spec §8.4（已覆蓋）；歷史計畫文件（Optimization／Remediation／本計畫 §1 盤點表）為 dated 記錄、不改寫                                                                              |
| ML-E1 | `done` | 2027-01-01 | `cargo test -p ukma-config` 15 passed；`-p ukma-composition` 52+1+1+2 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | `[language]` section（analyzer/folding/cross_lingual_expansion/detection）；env 覆寫保留                                                                                                                                                                                                                                       |
| ML-E2 | `done` | 2027-01-01 | `cargo test -p ukma-mcp --test config_ops` 13 passed（含新 `the_config_set_writes_the_language_section_and_refuses_unknown_keys_inside_it`）；`cargo test -p ukma-cli` 全綠（含新 `the_show_output_projects_the_language_section`）；全量 `-p ukma-mcp` 0 failed；fmt／clippy 0                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | **具名偏差**：`config.get` 不投影 `language`（response schema 為凍結 wire 工件，`[WIRE]` 未核准）；wire request schema 仍列 13 區段，但執行期合併層履約檔案格式既有的 `UkmaConfigFile.language`（修復 silent-drop 缺陷：獨送→INVALID_ARGUMENT、併送→無聲丟棄）；CLI `config show`＋樣板（14 區段）為非 wire 投影               |
| ML-F1 | `done` | 2027-01-01 | `cargo test -p ukma-integration --test multilingual_e2e` 6 passed／0 failed（既有 MEM-006／FO-005／ML-A5＋新 `ml_f1_...` ×3）；fmt／clippy 0；結果寫進 §10.1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | script 對 7 組（zh-Hant／ja／ko／de／ar／ru／th）：同語言命中＋跨語言不命中（誠實 absence）；analyzer 對比＝實測修正後對比（片段「好影」單字元命中／jieba 不命中——首版假設「習方」被實測推翻：jieba 切出獨立「學」「習」token；jieba 實測 cut 記錄於測試註解）；重建決定性（同版本 token 一致＋`cjk-jieba`／`v1`＋雙服務一致） |
| ML-F2 | `done` | 2027-01-01 | fmt exit 0；clippy -D warnings 0 warnings；`cargo test --workspace --all-targets --no-fail-fast` 281 組／3,967 passed／0 failed；contract-check 24,975／0；layer_graph 45／204 邊／VIOLATIONS 0；lock_poison 0／0；lang_coverage 五張表；dead_public 22 零引用（既有）；l0_checks 337／53／301                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | 基線對比全達標（組數 281=281、passed 3,967≥3,935、contract 24,975=24,975、violations／毒鎖 0）；兩處棘輪修復見 §12.1                                                                                                                                                                                                           |

### 10.1 驗收閘門（開立基線，2027-01-01）

| 閘門 | 命令                                                    | 2026-12-31 實測                        | 完整目標             |
| ---- | ------------------------------------------------------- | -------------------------------------- | -------------------- |
| 格式 | `cargo fmt --all -- --check`                            | exit 0                                 | exit 0               |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 0 warnings                             | 0 warnings           |
| 測試 | `cargo test --workspace --all-targets --no-fail-fast`   | 281 組／≥3,935 passed／0 failed        | ≥ 281 組、0 failed   |
| 契約 | `cargo run -q -p ukma-contract-check`                   | 24,975 checks／0 failed（中位 9.72 s） | ≥ 24,975、0 failed   |
| 分層 | `python scripts\audit\layer_graph.py`                   | 45 crate／203 內部邊／VIOLATIONS 0     | VIOLATIONS 0         |
| 毒鎖 | `python scripts\audit\lock_poison.py`                   | 0 站／0 檔                             | 0 站／0 檔           |
| 語言 | `python scripts\audit\lang_coverage.py`                 | **尚未存在**（ML-00 建立）             | 五張表齊、每張有計數 |

> **ML-00 必須把上表換成當次輸出**（格式：命令 ＋ 結果摘要 ＋ 日期）；本列不算「已執行」。

**2027-01-01 實測（ML-00 建立基線，本轮）**：

| 閘門 | 命令                                    | 2027-01-01 實測                                                                                     |
| ---- | --------------------------------------- | --------------------------------------------------------------------------------------------------- |
| 格式 | `cargo fmt --all -- --check`            | exit 0                                                                                              |
| 分層 | `python scripts\audit\layer_graph.py`   | 45 crate／204 內部邊／upward 13（1 dev-only＋12 port-inversion）／VIOLATIONS 0                      |
| 毒鎖 | `python scripts\audit\lock_poison.py`   | 0 站／0 檔                                                                                          |
| 契約 | `cargo run -q -p ukma-contract-check`   | 24,975 checks／0 failed                                                                             |
| 語言 | `python scripts\audit\lang_coverage.py` | 五張表齊（T1 語言訊號呼叫點、T2 wire 語言欄位×讀者、T3 analyzer 宣告×真值表、T4 語言設定、T5 摘要） |

**2027-01-01 ML-F2 全量驗收（收尾列）**：

| 閘門 | 命令                                                    | ML-F2 實測                               |
| ---- | ------------------------------------------------------- | ---------------------------------------- |
| 格式 | `cargo fmt --all -- --check`                            | exit 0                                   |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 0 warnings（真實 exit 0）                |
| 測試 | `cargo test --workspace --all-targets --no-fail-fast`   | 281 組／3,967 passed／0 failed           |
| 契約 | `cargo run -q -p ukma-contract-check`                   | 24,975 checks／0 failed                  |
| 分層 | `python scripts\audit\layer_graph.py`                   | 45 crate／204 內部邊／VIOLATIONS 0       |
| 毒鎖 | `python scripts\audit\lock_poison.py`                   | 0 站／0 檔                               |
| 語言 | `python scripts\audit\lang_coverage.py`                 | 五張表齊（T1..T5）                       |
| 死碼 | `python scripts\audit\dead_public.py`                   | 22 零引用（既有，含 `shard_of` → ML-C3） |
| L0   | `python scripts\audit\l0_checks.py`                     | 337 ops／53 碼／301 test id 全覆盖       |

> 基線對比（ML-F2 要求）：測試組數 281 = 281（不下降）、passed 3,967 ≥ 3,935（上升）、contract-check 24,975 = 24,975（不下降）、layer VIOLATIONS 0 = 0、lock poison 0 = 0 — **全達標**。驗收中修復的兩處棘輪（ukma-cli worker 測試的 unavailable 集因 ML-A6 接進快取而只剩 `watch_refresh`；architecture.rs 的 `service/mod.rs` 上限 2,850 → 2,900）記錄於 §12.1。

**2027-01-01 ML-F1 多語 E2E 品質閘（收尾列）**：

| 項目                | 命令                                                                                          | 實測                                                                                                                                                                                                                                     |
| ------------------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| E2E 套件            | `cargo test -p ukma-integration --test multilingual_e2e`                                      | 6 passed／0 failed（既有 MEM-006／FO-005／ML-A5＋新 `ml_f1_...` ×3）                                                                                                                                                                     |
| script 對（7 組）   | `ml_f1_each_script_group_hits_same_language_and_never_cross_matches`                          | zh-Hant／ja／ko／de／ar／ru／th：同語言查詢（scoped＋unscoped）僅命中自己的記錄；跨語言查詢不命中其他記錄——無譯本時的誠實 absence                                                                                                        |
| analyzer 開／關對比 | `ml_f1_analyzer_contrast_changes_what_a_fragment_query_retrieves`                             | 跨詞界片段「好影」（偏好｜影片）：無分析器（char 粒度）＝命中、jieba 詞粒度＝不命中；整詞「學習方式」兩配置皆命中（無 regression）——ML-B1 的 `[BEHAV]` 證據；jieba 實測 cut（文件切為 [使用者, 偏好, 影片, 學, 習, 方式]）記錄於測試註解 |
| 重建決定性          | `ml_f1_rebuild_determinism_tokens_and_retrieval_are_stable`                                   | 同一 analyzer 版本重跑 token 一致（×2＋fresh instance agree）；`cjk-jieba`／`v1` 自報穩定；兩個相同接線服務檢索結果一致                                                                                                                  |
| fmt／clippy         | `cargo fmt --all -- --check`／`cargo clippy -p ukma-integration --all-targets -- -D warnings` | exit 0／0 warnings                                                                                                                                                                                                                       |

> 對比方法的誠實註記：首版對比假設「詞粒度下跨詞界片段必不命中」被實測推翻（jieba 對「學習方式」切出獨立「學」「習」token，片段「習方」反而命中）——修正為跨「偏好｜影片」詞界的「好影」（jieba 的任何切法 {好}／{影}／{好影} 都不是文件詞 token），以實測 cut 為基準而非推測。

**2027-01-01 全計畫收尾驗收（24 done／1 blocked／0 todo）**：

| 閘門 | 命令                                                    | 實測                                      |
| ---- | ------------------------------------------------------- | ----------------------------------------- |
| 格式 | `cargo fmt --all -- --check`                            | exit 0                                    |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 0 warnings（真實 exit 0）                 |
| 測試 | `cargo test --workspace --all-targets --no-fail-fast`   | 283 組／4,003 passed／0 failed／0 ignored |
| 契約 | `cargo run -q -p ukma-contract-check`                   | 24,975 checks／0 failed                   |
| 分層 | `python scripts\audit\layer_graph.py`                   | 45 crate／204 內部邊／VIOLATIONS 0        |
| 毒鎖 | `python scripts\audit\lock_poison.py`                   | 0 站／0 檔                                |
| 語言 | `python scripts\audit\lang_coverage.py`                 | 五張表齊（T1..T5）                        |
| 死碼 | `python scripts\audit\dead_public.py`                   | 22 零引用（=基線）                        |
| L0   | `python scripts\audit\l0_checks.py`                     | 337 ops／53 碼／301 test id 全覆盖        |

> 基線對比（vs ML-F2 收尾列）：測試組數 283 ≥ 281（不下降）、passed 4,003 ≥ 3,967（上升：ML-F2 量測後另有新測試落地）、contract-check 24,975 = 24,975（不下降；DOC-05 行號 staleness 已於收尾前以 `gen_contracts.py`＋`cargo fmt` 更新 test-index.json）、layer VIOLATIONS 0 = 0、lock poison 0 = 0 — **全達標**。計畫狀態：24 done／1 blocked（ML-D2：`[WIRE]` 未核准，見 §10.2 與 §12.1）／0 todo。

**2027-01-01 ML-D2 收尾驗收（25 done／0 blocked／0 todo；`[WIRE]` 已核准）**：

| 閘門 | 命令                                                    | 實測                                      |
| ---- | ------------------------------------------------------- | ----------------------------------------- |
| 格式 | `cargo fmt --all -- --check`                            | exit 0                                    |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 0 warnings（真實 exit 0）                 |
| 測試 | `cargo test --workspace --all-targets --no-fail-fast`   | 283 組／4,006 passed／0 failed／0 ignored |
| 契約 | `cargo run -q -p ukma-contract-check`                   | 24,975 checks／0 failed                   |
| 分層 | `python scripts\audit\layer_graph.py`                   | 45 crate／204 內部邊／VIOLATIONS 0        |
| 毒鎖 | `python scripts\audit\lock_poison.py`                   | 0 站／0 檔                                |
| 語言 | `python scripts\audit\lang_coverage.py`                 | 五張表齊（T1..T5）                        |
| 死碼 | `python scripts\audit\dead_public.py`                   | 22 零引用（=基線）                        |
| L0   | `python scripts\audit\l0_checks.py`                     | 337 ops／53 碼／301 test id 全覆盖        |

> 基線對比（vs 前一全量收尾列）：測試組數 283 = 283（不下降）、passed 4,006 ≥ 4,003（+3：`the_capabilities_...` ×2（gateway_matrix）＋`the_decided_language_set...` ×1（memory-domain））、contract-check 24,975 = 24,975、layer VIOLATIONS 0 = 0、lock poison 0 = 0 — **全達標**。計畫狀態：**25 done／0 blocked／0 todo**。架構棘輪：`service/mod.rs` 上限 2933→2953（extend：ML-D2 getters 為服務狀態探针）；handler god-file 上限 2,000 為硬約束（無 KNOWN_LARGE 豁免）——投影 helper `language_capability` 置於 `handlers/mod.rs`（system.rs 維持 1999 行）。

### 10.2 `[WIRE]` 待核准清單

| 卡    | 選項                                    | 變更的契約語義                                               | 狀態                                                      |
| ----- | --------------------------------------- | ------------------------------------------------------------ | --------------------------------------------------------- |
| ML-A2 | `memory.search.language` 前綴匹配       | 已宣告篩選欄位由「精確匹配」擴為「前綴匹配」（命中集合變大） | 待核准                                                    |
| ML-A3 | 非 episode item 回應語言 `"en"`→`"und"` | 回應值語義（若 `view` 同源）                                 | 待核准                                                    |
| ML-A6 | 移除 `JobKind::TranslationCacheWarm`    | job kind 集合（registry）                                    | 待核准                                                    |
| ML-B2 | analyzer id 改名                        | 若 `fulltext_analyzers` 有 wire 消費端                       | 待核（ML-00 T3）                                          |
| ML-D2 | `system.capabilities` 加語言塊          | 回應形狀變更（data 加 `language` 塊）                        | 已核准並實作（2027-01-01 使用者指示「請修正」；見 §12.1） |

---

## 11. 追蹤矩陣（缺口 ↔ 卡 ↔ 錨點 ↔ 檢核）

| 缺口       | 卡           | 錨點（2027-01-01 實測）                                                                                                                                                                                                                                                                                                            | 檢核                                                                                           |
| ---------- | ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| （全）     | ML-00        | `scripts/audit/`（9 支）＋`README.md`                                                                                                                                                                                                                                                                                              | `python scripts\audit\lang_coverage.py`                                                        |
| D-01       | ML-A1        | `memory-domain/src/language.rs:293`；`service/search_ops.rs:974,1189`                                                                                                                                                                                                                                                              | `cargo test -p memory-domain`                                                                  |
| D-03       | ML-A2        | `memory-domain/src/search.rs:245`；`storage-ports/src/sharding.rs:50-62`                                                                                                                                                                                                                                                           | `cargo test -p storage-ports`                                                                  |
| D-04       | ML-A3        | `memory-domain/src/service/mod.rs:2288-2293`；`search_ops.rs:1774`                                                                                                                                                                                                                                                                 | `cargo test -p memory-domain`                                                                  |
| D-15       | ML-A4        | `memory-domain/src/language.rs:209-246`                                                                                                                                                                                                                                                                                            | `cargo test -p memory-domain --lib language`                                                   |
| D-02       | ML-A5        | `memory-domain/src/facts.rs:227-340`（`cross_lingual_gate_decision`／`gated_relation`／`decide_group`）；`service/lifecycle.rs` Calibrate；`ukma-integration/tests/multilingual_e2e.rs`                                                                                                                                            | `cargo test -p ukma-integration`                                                               |
| D-12       | ML-A6        | `memory-domain/src/service/mod.rs:87,946`；`service/maintenance.rs:70-94`                                                                                                                                                                                                                                                          | `cargo test -p memory-domain --test maintenance`                                               |
| D-13/D-14  | ML-B1        | `memory-domain/src/search.rs:95,126`；`ukma-composition/src/cjk.rs`；`attach.rs:311-324`                                                                                                                                                                                                                                           | `cargo test -p ukma-composition`                                                               |
| D-10       | ML-B2        | `storage-ports/src/testing.rs:517`（`analyzers()` 誠實 id）；sqlite／embedded／router 宣告；`scripts/audit/lang_coverage.py` T3                                                                                                                                                                                                    | `cargo test -p storage-ports`                                                                  |
| D-08       | ML-B3        | `document-intelligence/src/service/search.rs:20-30`                                                                                                                                                                                                                                                                                | `cargo test -p document-intelligence`                                                          |
| D-09       | ML-B4        | `code-intelligence/src/service/symbols.rs:39-40`；`search.rs:56`；`fts5.rs:276-280`                                                                                                                                                                                                                                                | `cargo test -p code-intelligence`                                                              |
| D-11       | ML-B5        | `adapters/postgres/src/lib.rs`：`segment_cjk`／`CJK_ANALYZER_ID`／`backfill_search_text`／search CJK 分支                                                                                                                                                                                                                          | `cargo test -p ukma-adapter-postgres --lib`                                                    |
| D-10       | ML-B6        | `adapters/mysql/src/lib.rs`：capability 註記＋無 DB 宣告測試；`fulltext_port.rs`：`search_sql` 純函式＋測試                                                                                                                                                                                                                        | `cargo test -p ukma-adapter-mysql`                                                             |
| —          | ML-B7        | `storage-ports/src/fold.rs`（共用 fold 表）；`memory-domain/src/index.rs`（`fold`/`set_fold`）；`service/mod.rs`（`with_diacritic_fold`）；`service/search_ops.rs`（查詢 fold）；`ukma-composition/src/attach.rs`（`attach_diacritic_fold`）                                                                                       | `cargo test -p storage-ports --lib fold`；`--test fold_search`                                 |
| D-17       | ML-B8        | `embedding-engine/src/lib.rs:412`（預設）、`:404-474`；`models/manifest.json`；`service/mod.rs:1292-1300`；`README.md:624,882,1019`                                                                                                                                                                                                | `cargo test -p embedding-engine`；`cargo test -p ukma-cli --lib`                               |
| D-06       | ML-C1        | `retrieval-engine/src/lib.rs:557-604`；`service/search_ops.rs:974`                                                                                                                                                                                                                                                                 | `cargo test -p memory-domain`                                                                  |
| D-05       | ML-C2        | `memory-domain/src/service/namespaces.rs`（`detect_content_language`/`ns_metadata`/write/move/copy）；`service/mod.rs`（`NamespaceResource.language`）；`storage-ports/src/sharding.rs`（`LANGUAGE_METADATA_KEY` 讀者＋2-shard 測試）                                                                                              | `cargo test -p memory-domain --test namespace_language_shard`                                  |
| D-05       | ML-C3        | `memory-domain/src/language.rs:43`（`shard_of` 保留＋註記）                                                                                                                                                                                                                                                                        | `python scripts\audit\dead_public.py`（不在清單）                                              |
| D-07       | ML-D1        | `document-intelligence/src/service/search.rs`（語言過濾）；`domain.rs:855`（`languages` 欄位）；`tests/dapi_matrix.rs`（`ml_d1_...`）                                                                                                                                                                                              | `cargo test -p document-intelligence`                                                          |
| —          | ML-D2        | `memory-domain/src/language.rs`（`detection_languages`）；`memory-domain/src/service/mod.rs`（`cjk_analyzer`／`embedding_model` 探针）；`ukma-mcp/src/handlers/mod.rs`（`language_capability` helper）；`ukma-mcp/src/handlers/system.rs`（投影）；`contracts/schema/v1/system.capabilities.response.schema.json`（`language` 塊） | `cargo test -p ukma-mcp --test gateway_matrix the_capabilities`；`cargo test -p memory-domain` |
| —          | ML-D3        | `README.md`（誠實邊界）；`docs/UKMA_v0.2.0_Full_Spec.md`（§2.1／§8.4／§10）；`docs/Fractal_Memory_Spec.md`（§1.1／§11）；`docs/Document_Intelligence_Spec.md`（檢索條目）；`docs/Code_Intelligence_Spec.md`（§4.2）；`docs/UKMA_Configuration_Template.md`（ML-E2 已做）                                                           | 四道閘門＋grep 前後對照                                                                        |
| D-13       | ML-E1        | `ukma-config/src/lib.rs:75-103,312-361`；`attach.rs:311-324`                                                                                                                                                                                                                                                                       | `cargo test -p ukma-config`                                                                    |
| D-13       | ML-E2        | `ukma-mcp/src/handlers/config_unified.rs`（`any_provided`＋`merge_section!` language）；`ukma-cli/src/commands/config_commands.rs`（`show()` language 投影）；`docs/UKMA_Configuration_Template.md`（第 14 區段）；`ukma-mcp/tests/config_ops.rs`（language 測試）                                                                 | `cargo test -p ukma-mcp --test config_ops`；`cargo test -p ukma-cli`                           |
| D-01..D-16 | ML-F1、ML-F2 | `ukma-integration/tests/multilingual_e2e.rs`（ML-F1：新 `ml_f1_...` ×3——script 對／analyzer 對比／重建決定性）；全量驗收見 §10.1                                                                                                                                                                                                   | `cargo test -p ukma-integration --test multilingual_e2e`；四道閘門                             |

---

## 12. 不做清單（防止重複發現）

1. **不新增操作**：除了經 `[WIRE]` 核准；本計畫所有 op 都是既有 337 條的履約或行為修正。
2. **不改 `api_version`／欄位型別／欄位集合／錯誤碼集合**（53 碼封閉）；`[WIRE]` 選項未核准前不得採行。
3. **不做語意翻譯做為預設查詢路徑**：跨語言命中仍走「已核准譯本（`review_extraction`）」與 ML-A6 的快取；LLM 查詢翻譯是另案，且需 opt-in 設定與 `[BEHAV]` 記錄。
4. **不引入外部分詞服務或新依賴**（`[ND]`）：`zhparser`／`pg_jieba` 屬外部映像依賴，超出範圍；`jieba-rs` 已在 workspace（`ukma-composition/Cargo.toml:46`）。
5. **不宣稱 postgres 支援 CJK**，除非 ML-B5 選項 A 落地並有實際量測；live DB 本機無服務 → 測試 skip 標「未執行」。
6. **不猜語言**：`DetectionBasis` 必須同 tag 持久化（已在）；`und-*` 候選不得當成語言判決（ML-A1 的硬規則）。
7. **不刪 / 不改 `tests:` id**；不刪 `contracts/api/test-index.json` 的棘輪（`TEST_BINDING_FLOOR = 112` 只升不降）。
8. **不把 `scripts/audit/*.py` 變成 runtime 依賴**（Python 只做靜態量測）。
9. **不全面重寫 tokenizer**：只做 ML-B3／B4 的 Unicode 小寫與 CJK bigram；三份 tokenizer 合併成一份是 `[ARCH]` 另案。
10. **不量化「全面支援」的低資源語言**：無 stopword 表、無分詞器、無空白分詞的語言（泰等）維持 `und-*`／char 粒度，並在文件明說（誠實界線）。
11. **不動 SDK（Go/Python/TS）**：語言欄位已在 wire；SDK 不需改。
12. **不執行 live DB／ONNX 資產量測**：postgres／mysql／qdrant／neo4j 的 live 路徑、`bge-m3-int8`／`bge-reranker-v2-m3` 的推論都在本機無資源 → 標「未執行」，不宣稱通過。
13. **不改 `memory.search` 的 wire 形狀來放 report**：頻道 report 是內部；要放上 wire → `[WIRE]` 另案。
14. **兩輪計畫的已結案項不重開**（47 張 RM/OP 卡的決定仍在；本計畫只處理語言）。

### 12.1 本輪偏差記錄（2027-01-01）

- **ML-A3（非 wire 選項 B）**：`head_language` 對非 episode item 仍回 `"en"`，**不改** `"en"`→`"und"`。理由：`"en"`→`"und"` 是回應值語義變更（`[WIRE]`，§10.2 待核准）；未核准前保留 `"en"`，ML-A1 的 `detected` 訊號已在搜尋路徑提供查詢語言（不改回應值）。偏差：wire 回應語言欄位對非 episode item 仍為 `"en"`（誠實邊界：這是既有語義，非本輪引入）。
- **ML-A2（只做浅正規化）**：`normalize_language_tag` 只做 trim／小寫／`_`→`-`；**不做**前綴匹配（`zh`→`zh-Hant` 是 `[WIRE]`，§10.2 待核准）。偏差：`memory.search.language` 的精確匹配語義不變。
- **ML-B8（qwen3 manifest 離線-only）**：`models/manifest.json` 加了 `qwen3-embedding-0.6b-int8` 條目，但 `model.onnx` 的 `url` 與 `sha256` 皆空——本機無已轉換、已 pin 的 INT8 ONNX 資產，無法捏造 digest。偏差：`ukma model install qwen3-embedding-0.6b-int8` 只能走離線 `--from <dir>`；網路路徑 fail-closed。取得轉換後補 pin 即開網路路徑。
- **ML-C1（report 是內部）**：`plan(QueryHints)` 的 executed/skipped 併入內部 `ChannelReport`（`search_with_report`，`#[doc(hidden)]`），**不新增 wire 欄位**（§12 第 13 條）。偏差：`memory.search` 的 wire 回應無 report。
- **ML-B1（未接 `[language] analyzer` 到 report）**：`CjkAnalyzer` 加了 `name()`/`version()`，jieba 命名 `cjk-jieba`/`v1`；但 `ChannelReport.defaults` 尚未記 tokenizer 名稱（本輪未做，屬 ML-B1 第 3 點的殘留）。偏差：report 未明示 tokenizer 版本。
- **ML-E1（reserved 欄位，folding 已接、其餘保留）**：`[language]` 的 `folding` 已接行為（ML-B7：保守 diacritic fold，default off，見下條）；`cross_lingual_expansion`／`detection` 仍是保留位（cross-lingual 屬 ML-C 系列、detection 永遠跑），未接行為。偏差：設 `cross_lingual_expansion`／`detection` 不改變行為（文件已註明 reserved）。
- **ML-A6（快取是 derived projection）**：`InMemoryTranslationCache` 由 `review_extraction` 餵入；`put` 拒絕不失敗 review（canonical `translations[]` 是記錄）。OP-C1 釘樁測試（舊 gap 訊息）轉正向——這是「棘輪編碼舊限制」的預期修正。
- **ML-F2 驗收 — 兩處棘輪修復**：(1) `ukma-cli/tests/cli.rs` worker 測試的 build-independent unavailable 集由 `[translation_cache_warm, watch_refresh]` 轉為 `[watch_refresh]`——ML-A6 把快取接進 composition root 後 `translation_cache_warm` 在所有 build 都可運行（舊斷言編碼的是 ML-A6 前狀態；測試現在反向釘住 ML-A6 行為）。(2) `memory-domain/tests/architecture.rs` 的 `service/mod.rs` 上限 2,850 → 2,900——ML-A6（+32：port 預設實作＋歷史註解）與 ML-B8（+20：`index_vector_profile`＋profile 切換守門）合法增加 +48 行；這些是無可搬移的 service-level 縫，且 split 無法完全消除超限，故「split-or-extend」決策記錄為 **extend**。
- **ML-A5（`[BEHAV]` 跨語言合併閘）**：`cross_lingual_gate` 接進 canonical concept 相遇處——`find_conflicts`（經 `gated_relation`）與 consolidation 的 Calibrate 階段（經 `decide_group`）。同語言配對保留未經 gate 的 `classify`（1.0）路徑；跨語言配對須通過 entity match＋calibrated similarity＋qualifier 相容＋provenance 有效。行為改變（§10 備註）：`find_conflicts` 的跨語言命中集有兩處預期改變——(a) 譯文 object（store 內無 calibrated similarity）不再是 conflict（translation is not a denial）；(b) provenance 無效（reviewer reject／stale）的跨語言雙生 now 是 conflict（拒絕走既有衝突通道，永不靜默覆蓋）。無新增錯誤碼（53 碼封閉保持）。具名邊界：`verify_fact` 的 contradiction 推導保留未經 gate 的 `classify(THETA_ALIGN)` 路徑——計畫的 ML-A5 錨點點名 `find_conflicts`／`propose_fact` 為相遇處；改 MAPI-11 推導是另一個 `[BEHAV]` 決策。`propose_fact` 不計算關係（只插入），此處無 gate 可接。
- **ML-B2（宣告誠實化，無 `[WIRE]`）**：先決檢查確認 `AdapterCapabilities.fulltext_analyzers` **無 wire 消費端**——wire schema 的 `adapters[].capabilities` 是 free-form 物件（`additionalProperties: true`），`system.capabilities` handler 不輸出它；純 Rust 內部能力宣告。故採選項 1：宣告改與實際行為一致的 id（`icu-v1`→`unicode-lower-v1`、`cjk-jieba-v1`→`cjk-bigram-v1`），覆蓋 `storage-ports`（`analyzers()`＋in-memory 探針）、sqlite（`lib.rs`／`fts_store.rs`）、embedded、storage-router 測試fixture 與 negotiation stub；`postgres-simple`／`ngram-v1` 本就誠實，未動。呼叫端 `analyzer` namespace 標籤（測試的桶名）為任意字串，保留原樣（T3 已分類為 caller-chosen labels）；ml002 測試 id 不變（§12 規則 7），其斷言與桶改用宣告 id；`lang_coverage.py` T3 對照表與 `test-coverage.json` ML-002 note 同步更新。`cjk-jieba-v1` 只有在真的接 jieba（另案，需把 jieba 下沉到 adapter）才能再用。
- **ML-B5（postgres CJK，選項 A）**：adapter 端分段落地——`segment_cjk`（純函式：每個 CJK run 補其字元 bigram ＋ 整個 run，兩側補空格避免與相鄰拉丁字符合併成單一 `simple` lexeme）；index 時存 `search_text`（新欄位，`ALTER TABLE ... ADD COLUMN IF NOT EXISTS` ＋ connect 時對 NULL 行回填）；search 在 `postgres-simple-cjk-bigram-v1`（新宣告 id，`postgres-simple` 保留）下用 `to_tsvector('simple', COALESCE(search_text, all_text))` 對 `plainto_tsquery('simple', 分段查詢)`。具名偏差：(1) **field 於 CJK analyzer 不套用**——分段索引是文件層級（`search_text` 涵蓋所有欄位），per-field 分段索引需 per-field 分段欄位（未做）；(2) **RM-E11 釘樁斷言反轉**——`canonical_contract.rs` 的「no CJK analyzer is claimed」斷言編碼的是 ML-B5 前的限制，now 改為宣告雙 id（`postgres-simple` ＋ adapter 端分段的 `postgres-simple-cjk-bigram-v1`；該測試非 registry id，可改）；(3) **live 路徑未執行**——本機無 PostgreSQL 服務（§12 規則 12），`needs_server!` 測試如設計 skip；檢核以純函式單元測試＋宣告測試為準。`segment_cjk` 對已分段文本不冪等（長 run 的 whole-token 會再生 bigram）——設計上無害：`search_text` 只在 index 時從原始 `all_text` 計算一次。
- **ML-B7（fold 表保守、default off、非 transliteration）**：共用 fold 表落在 L2a（`storage-ports/src/fold.rs`），**只收不會造成跨語言語義衝突的字元**——排除 å／æ／ø（丹麥語三角，`ål`≠`al`）、đ（克羅埃西亞 dz／越南 d 的跨語言衝突）、ł ŧ ħ ð þ ß（stroke 字母／1→2 fold 不符 char→char 表）、鼻音 ogonek（ą ę į ų，波蘭／立陶宛鼻化元音）、土耳其 ı／İ（卡片指示走 Unicode 小寫規則，不自創；tokenizer 既有 `to_lowercase` 已處理）。**不用 NFD**（`unicode-normalization` 是新依賴，違反 `[ND]`）＝手工保守表。接線：memory-domain index（`upsert`/`set_rank_fields`/`rebuild` 帶 `fold` 旗標）＋查詢路徑（`search_ops` 單／多 query 同折）＋composition `attach_diacritic_fold` 讀 `[language] folding`（default off；index 與查詢兩側必須同折，否則 tokens 不匹配）。**fold ≠ transliteration**：`Schönbrunn`→`schonbrunn`（ö 摺成 o），**不**是 `schoenbrunn`——測試釘住。default off＝tokenize 與從前完全相同（零行為變更）；啟用是部署決策（同 CJK analyser 的契約：啟用後第一次 rebuild 重新 tokenize 所有文件）。
- **ML-C2（[BEHAV] 分片生產者從 0 → 有；language 是 derived）**：`ukma.language` 生產者落地——`NamespaceResource.language`（`#[serde(default)]`，向後相容舊的持久化記錄）只在 **decided 偵測**（vocabulary 或 script-unique：kana→ja、Hangul→ko）時寫入；`und-*` 候選／undetermined＝誠實 absence（無 key→shard 0，永不猜，ML-A1 硬規則）。偵測在 `namespace_write` 有 vector port attachment 時 best-effort 讀 artifact 內容（讀取失敗／非 UTF-8／無 artifact store→`None`，**不** fail the write）。`ns_metadata` 帶 `LANGUAGE_METADATA_KEY`；move／copy **承載** source 的 language（同內容同語言，不重偵測）；`PreExisting` 型別帶 language 讓 vector rollback 忠實還原。2-shard 測試的 tag 對（`en`→shard 0、`zh-Hant`→shard 1）以 `language_shard` **驗證**（非假設）。**[BEHAV]**：有 vector port 的部署，向量現在真正依語言分片（前：生產者 0，全落 shard 0）；無 vector port 的部署無變更。partitioning 仍只改佈局不改可見性（search 全 shard fan-out）。
- **ML-D1（document 語言＝宣告的 `language_hint`，非自動偵測）**：`document.search.languages` 的過濾以 document 的 `language_hint`（呼叫端宣告，ML-A2 浅正規化後精確比對）為語言來源；**無 hint 的 document 不命中任何語言過濾**（fail-closed，誠實 absence）。卡片原步驟 1 的「偵測決定」未做：document-intelligence 沒有語言偵測器，自動偵測需要跨域依賴或新依賴，且違反「不猜」原則（§12 規則 6 的同類界線）——偏差：`languages=["zh"]` 不比對 `zh-Hant` document（前綴匹配是 ML-A2 的 `[WIRE]` 偏差，未核准）；呼叫端未宣告 `language_hint` 時語言過濾等于排除全部（呼叫端須宣告或不用過濾）。`language_hint` 已在 wire（`DocumentSource`）與 persistence（`live_documents.language_hint` 欄位）——本卡純履約過濾端，無 `[WIRE]`。
- **ML-E2（`config.get` 不投影 `language`；wire whitelist 不改）**：先決檢查確認 `system.config_set` request schema 與 `system.config_get` response schema 皆為嚴格 whitelist（13 區段、`additionalProperties: false`；hand-written 工件、無產生器）。依 §12 規則 1／2（`[WIRE]` 未核准）：**published schema 工件不改**，`config.get` 回應不加 `language` 塊（加了會使回應違反 published schema，strict 客戶端將拒收）。`language` 的投影落在三個非 wire／執行期表面：(1) CLI `ukma config show` 輸出 `language` 區段（analyzer／folding／cross_lingual_expansion／detection；`the_show_output_projects_the_language_section` 釘住）；(2) 樣板新增第 14 區段 `[language]`（檔案格式文件，含 reserved 欄位的誠實註記）；(3) `config_set` handler 的 `any_provided`＋`merge_section!` 履約 `UkmaConfigFile.language`——這是一致性修復而非 wire 變更：檔案格式自 ML-E1 已有此區段，handler 的合併清單卻與之漂移（既有缺陷：`{"language":…}` 獨送→INVALID_ARGUMENT「至少一個區段」、與他區段併送→language 被**無聲丟棄**且回報成功）。偏差：執行期接受 `language` 但 published request schema 未列（schema-following 客戶端不受影響——它們不會送此區段；跟隨 schema 的文件用戶靠樣板）。language 區段內的未知鍵仍拒（`LanguageFile` 的 `deny_unknown_fields`→INVALID_SCHEMA；測試釘住）。`config_get` 的既有測試（`the_config_get_returns_every_section_and_the_load_report`）未動——讀路徑維持 13 區段。
- **ML-D2（`system.capabilities` 語言塊可見性；`[WIRE]` 已核准並實作）**：先決動作確認 response schema 嚴格（root＋data `additionalProperties: false`）→ 加 `language` 塊是回應形狀變更＝`[WIRE]`。**2027-01-01 使用者指示「ML-D2 `blocked`，請修正」構成對此 `[WIRE]` 變更的核准**，依卡片解鎖路徑實作：`system.capabilities` 回應加 `language` 塊——`analyzer`（接續的 CJK analyzer name/version，或 null＝歷史單字元粒度）、`detection_languages`（偵測器 decided 集：12 詞彙語言＋ja/ko；共用腳本家族 stay `und-*` 候選、不列入）、`embedding_model`（active embedding profile 或 null＝未接 embedder）、`multilingual`（analyzer 或 fold 啟用）。全部從 MemoryService 執行期事實投影（無新量測）。落位：投影 helper `language_capability` 在 `ukma-mcp/src/handlers/mod.rs`（非 system.rs——handler god-file 上限 2,000 行是硬約束，system.rs 維持 1999）；`memory-domain` 加 `detection_languages()`＋`cjk_analyzer()`／`embedding_model()` 狀態探针。Schema：`data.properties` 加 `language`（object、內部 required 四欄）但**未入 `data.required`**（pure additive——不改既有 required 集；handler 無條件輸出它）。誠實備註（保留先決發現）：現行 handler 輸出鍵（`spec_version`／`domains`／等）與 published schema 的 data 屬性（required `operations_count`／`limits`／`adapters`）**本就不一致**——schema 是 preliminary（repo 指示）、執行期無 schema 驗證中介層；此既有漂移非本卡修復（亦不宣稱修復）。檢核：`cargo test -p ukma-mcp` 351 passed（含 2 新語言塊測試）；`cargo test -p memory-domain` 全綠；architecture 棘輪 `service/mod.rs` 2933→2953（extend）；fmt／workspace clippy 0；contract-check 24,975／0。

### 12.2 檢驗修正回合（2027-01-01，逐卡複核後）

2027-01-01 對本計畫 25 卡逐行複核後修正下列缺陷；每一項均有對應 Rust 測試且實際執行（見末尾清單）：

- **ML-B1（預設 `jieba` 已落地）**：`LanguageSettings.analyzer` 預設 `Some("jieba")`（`ukma-config`）；`attach_cjk_analyzer` 的 `None`／空值／`jieba` 一律接 `JiebaCjkAnalyzer`，`char`／`none` 保留單字元粒度。`docs/Fractal_Memory_Spec.md:28` 與樣板（`"analyzer": "jieba"`）同步。殘留不變：`ChannelReport.defaults` 仍未記 tokenizer 名稱（原 §12.1 ML-B1 條）。
- **ML-E1（非法值＝具名啟動錯誤）**：`attach_cjk_analyzer` 改回傳 `Result<MemoryService, String>`；閉集外的值（env 或檔案）回傳具名 `Err`，不再 `eprintln` 後降級；空白的 `UKMA_CJK_ANALYZER` 視為未設（不遮蔽檔案值，與 config 層 `env_nonempty` 一致）。`ukma-config` 補 4 條 `[language]` 測試（預設／檔案＋env 覆寫／非法值保留不強轉／往返序列化）；`ukma-composition` 補 3 條 attach 測試（預設 jieba／char・none・env 覆寫・空 env／非法值具名拒絕）。
- **ML-A6（`translator_version` 進鍵；warm 真的從已核准譯本預熱）**：`facts::Translation` 加 `#[serde(default)] translator_version`（舊 snapshot 可載入）；`TranslationFeed` 帶 proposal 的 `translator_version`（原硬編 `"review-extraction-v1"` → 不同譯者版本碰撞）；`TranslationCachePort::warm` 簽名加 `seeds: &[TranslationSeed]`，`translation_cache_warm` 由 canonical `MemoryItem.translations`（`verified` 者）投影種子（來源文字＝head.content、revision＝head etag、source_lang＝decided 偵測否則 `head_language`），新行程可由 `translations[]` 重建快取（無 LLM）；種子缺件（如舊資料無版本）跳過不捏造。source_lang 不再可能是 `und-*`。**具名界線**：快取仍無檢索路徑的讀取者（`get` 是 port 面，由測試釘住）——本次不改檢索語意。
- **ML-B8 第 4 點（composition 預設語義）**：`[embedding] model` 未設時走 `attach_default_embedder`——`onnx` build 且 ledger 有 `bge-m3-int8` 就接上；未 provision／載入失敗保持 lexical-only 並在 stderr 記錄，**不是**啟動錯誤（預設不是操作者的陳述）；顯式設定仍維持 named 啟動錯誤；無 `onnx` feature 的 build 保持 lexical-only（編譯期事實）。
- **ML-A1**：`query_language` report 值改為計畫指定格式 `declared`／`detected:<tag>/<basis>`／`preference`／`none`（新增 `decided_query_detection` 帶回 `DetectionBasis`）；**偵測語言在「per-document 語言係數」也排在語料偏好之前**（宣告 > 偵測 > 偏好；原實作只有 trust 乘積用偵測、係數仍用偏好，在偏好為他語的語料上兩信號互相抵消 0.85 vs 0.855）；`is_mixed_script` 將平假名＋片假名視為同一字族（kana）——日語查詢不再被誤判 multilingual（`candidate_tags` 因而成為測試覆蓋的保留表面，同 `shard_of` 模式）；`plan.executed` 亦併入 report（重複的 vector／bm25 除外）。**對 `memory.rule_search` 的偵測步驟不採行（具名偏離）**：該路徑無 effective-language 鏈，把偵測填入 `language` 子句欄位等於「猜語言」（違反 §12 規則 6）；維持不偵測。
- **ML-A2／ML-A5**：`facts` 的語言比較改用 `normalize_language_tag`（`zh-Hant`≡`zh-hant` 不再被當跨語言而進 gate）；`language_shard(Some(""))` 與 `None` 同歸 shard 0（與 normalize 文件契約一致）。
- **ML-A4**：移除 `VOCABULARY_DE` 的 `"made"`（英文詞，非德語 stopword）。
- **ML-B7**：diacritic fold 補到 `skill_find` 表面（skill 投影與查詢兩側同折，同一個 `self.fold`）。
- **ML-B4 第 3 點（`fts5.rs` 決策）**：具名偏離——`code-intelligence/src/fts5.rs` 維持「有測試、無產品消費者」；接上符號搜尋會改排序（`[BEHAV]`）且非本計畫承諾，留待另案。
- **ML-B3 測試**：`dapi_matrix` 的 ML-B3 測試補上計畫列出的土耳其 `İ` 案例（`İSTANBUL`／`İstanbul` 按 Unicode 小寫折為相同字串）。
- **ML-D2 文件同步**：`README.md`、`docs/UKMA_v0.2.0_Full_Spec.md` §2.1／§8.4 的「`system.capabilities` 不投影語言塊／`blocked`」舊敘述改為已核准且實作（additive）。
- **量測腳本**：`scripts/audit/lang_coverage.py` T1 忽略 `//` 註解內提及（只算呼叫點）；T3 解析同檔 `&str` 常數（postgres 現在列 `['postgres-simple', 'postgres-simple-cjk-bigram-v1']`）。
- **架構棘輪**：`service/mod.rs` 2,953→2,972、`ukma-composition/src/lib.rs` 2,023→2,163（皆 extend 並附理由註解；同時修正先前錯位的 composition 條目註解）。
- **本回合實際執行**：`cargo test -p memory-domain --all-targets` 680 passed／0 failed；`-p storage-ports --all-targets` 53／0；`-p ukma-composition --all-targets` 64／0（另 `--features onnx` 54／0）；`-p ukma-config` 19／0；`-p document-intelligence --all-targets` 149／0；`-p ukma-mcp --all-targets` 351／0；`-p ukma-integration --test multilingual_e2e` 6／0；`-p ukma-cli --lib` 167／0（重跑一次：首次有一次與本修改無關的既有 tempdir 時序性 flake）；`cargo fmt --all` exit 0；`cargo clippy -p memory-domain -p storage-ports -p ukma-config -p ukma-composition -p document-intelligence --all-targets -- -D warnings` 0 warnings；`python scripts\audit\lang_coverage.py` exit 0。
- **全量驗收閘（2027-01-01，全綠）**：`cargo test --workspace --all-targets --no-fail-fast` **283 組／4,018 passed／0 failed**（基線 283 組／4,006；+12 為本回合新增測試；先前 `ukma-cli` 的 tempdir 時序性 flake 未復現）。`cargo clippy --workspace --all-targets -- -D warnings` **0 warnings**。`cargo run -q -p ukma-contract-check` **24,975／0**——DOC-05 曾 stale（本回合 `dapi_matrix.rs` 加土耳其案例測試使行號漂移），以 `gen_contracts.py` 重新生成修復；生成同時把 `sdk/python/ukma_operations.py` 對齊已提交的 `system.capabilities.response.schema.json`（補 `language` 欄位；TS／Go SDK 本已同步），Rust 生成檔的格式噪音經 `cargo fmt --all` 收斂為零 diff。`layer_graph.py` **VIOLATIONS 0**（45 crates／204 內部邊／13 上行邊皆屬合法類別）。`lock_poison.py` **0 站點**。`dead_public.py` exit 0（1,650 個 L2/L3 `pub fn`、22 個零引用為資訊性清單）。`l0_checks.py` **53 個錯誤碼全部在源碼被引用；test ids 301／301 覆蓋**。

---

## 13. 附錄 A — 環境注意事項（實測）

### A.1 C 工具鏈（Windows）

每個新終端跑 `cargo` 前先設：

```powershell
$env:CC="E:\UKMA\mingw64\bin\gcc.exe"; $env:CXX="E:\UKMA\mingw64\bin\g++.exe"
$env:AR="E:\UKMA\mingw64\bin\ar.exe"; $env:RANLIB="E:\UKMA\mingw64\bin\ranlib.exe"
$env:PATH="E:\UKMA\mingw64\bin;$env:PATH"
```

### A.2 `cargo` 的 stderr 會讓 PowerShell 回 exit 1

以 `Finished … in Ns` 與 `test result:` 行判斷成敗，不要看 `$LASTEXITCODE`。

### A.3 編輯 CJK 文件的坑

不要用 `Get-Content`／`Set-Content` 改含 CJK 的 `.md`（PowerShell 5.1 以 ANSI 解碼，會弄壞字元）；用編輯工具或 `[System.IO.File]::ReadAllText/WriteAllText`。

### A.4 長測試與磁碟

全工作區測試前先看 `Get-PSDrive E` 的 `Free`（< 5 GB 先刪 `target\debug\incremental`）；不要與其他 `cargo` 並行（同一個 target 目錄鎖）。

### A.5 跑 Python

多行 `python - <<EOF` 會卡住；腳本寫成 `.py` 再跑。PowerShell 5.1 會吃掉 `python -c "…"` 的雙引號 → 一律用檔案。

### A.6 `scripts/audit/*.py` 的既有陷阱

- `find_callers.py` 必須切在**檔尾**的 `#[cfg(test)] mod`（Optimization 計畫 OP-C4 的修正）；ML-00 的 T1 沿用這個切法。
- `dead_public.py` 以詞頻計數；`lang_coverage.py` 的 T1 也要避免把註解裡的符號算成「呼叫」。

---

## 附錄 B — 量測腳本（ML-00 之後常設）

| 腳本                     | 產出                          | 本計畫用到的地方                  |
| ------------------------ | ----------------------------- | --------------------------------- |
| `lang_coverage.py`（新） | T1..T5 五張表                 | ML-00、ML-A1、ML-B2、ML-D1、ML-F2 |
| `layer_graph.py`         | 層級矩陣、逆行邊              | ML-F2                             |
| `lock_poison.py`         | 取鎖站點                      | ML-F2                             |
| `dead_public.py`         | 零引用 `pub fn`               | ML-C3                             |
| `find_callers.py`        | 指定符號的產品呼叫點          | ML-00（T1 的切法）                |
| `l0_checks.py`           | fixture／錯誤碼／test id 覆蓋 | ML-F2                             |
