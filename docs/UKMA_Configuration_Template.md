# UKMA 統一設定檔完整範本（ADR-105）

> 權威來源：`crates/ukma-config/src/lib.rs`（實作）與
> `contracts/api/operation-registry.yaml`（SYS-49..54 線路操作）。
> 本文件與實作逐欄核對（2026-12-29）；若與程式碼不一致，以程式碼為準。

---

## 1. 設定檔位置與解析順序

UKMA 只有**一個**設定檔表面，分兩層；每個欄位Independent解析（12-factor 優先序）：

| 層級     | 路徑                                                            | 覆寫環境變數       |
| -------- | --------------------------------------------------------------- | ------------------ |
| 專案層   | `<project>/.ukma/ukma.json`                                     | `UKMA_CONFIG`      |
| 使用者層 | `~/.ukma/ukma.json`（Windows：`%USERPROFILE%\.ukma\ukma.json`） | `UKMA_USER_CONFIG` |

> **`ukma init` 会播种專案層**：init 在写 manifest 的同时，若 `.ukma/ukma.json`
> 尚不存在，会建立一个只含 `profile.project_id` 的初始档，其值由**專案目录名称**
> 推导（小写、非 `[a-z0-9]` 字符转 `-`、连续 `-` 合并、首尾 `-` 去除；全非 ASCII
> 名称回退 `default`）。这让每个 workspace 自动得到自己的 storage scope，无需手动
> 编辑。**已存在的档永不被覆盖**（操作者可能钉住了特定 id／tenant／backend）；要改
> 就手动编辑该档。`init` 的输出会回报播种结果（`config seeded profile.project_id=…`
> 或 `already present (not overwritten)`）。
>
> **`ukma init --derive-tenant`（opt-in）**：额外把 `profile.tenant_id` 播种为
> **作業系統使用者帳號**（Windows `USERNAME`／Unix `USER`・`LOGNAME`，取第一个
> 非空值，经与 project_id 相同的 slug 规则处理）。预设关闭，因为 tenant 语义上
> 是**组织／团队**而非个人——用 OS 账号当 tenant 会把同团队成员拆进不同 tenant。
> 若三个环境变量都取不到，init 直接以 config 错误拒绝（不播种、不留半成品档）。
> 需要跨机器统一 tenant 时，仍建议手动在档内钉住 `tenant_id`。

每個欄位的解析順序：

```
環境變數（已設定且非空）  →  專案層檔案  →  使用者層檔案  →  編譯期預設值
```

**設計原則（實作強制，非文件承諾）：**

1. **憑證永不落盤**：每個需要憑證的區段只記錄「環境變數名稱」
   （`*_env` 欄位），值在使用時才從環境讀取。檔案中出現明文憑證欄位
   （例如 `llm.api_key`）會**解析失敗**（`deny_unknown_fields`）——
   拒絕寫入是誠實的拒絕，靜默接受會是憑證外洩。
2. **檔案不存在**是一種狀態（「尚未設定」），不是錯誤。
3. **檔案格式損壞**絕不靜默：由 `LoadReport` 報告（檔名＋原因）且該層被
   跳過——改錯欄位的操作者看到的是拒絕原因，不是莫名的預設值。
4. 每個解析後的值都帶有**來源**（`env` / `file` / `default`），
   `ukma config show` 可以指出值從哪裡來。

**舊檔 migrations**：本檔取代 `~/.ukma/llm.json` 與 `~/.ukma/db.json`
（兩者已棄用）。搬遷指令：

```bash
ukma config migrate   # 把舊檔內容併入統一設定檔
ukma config show      # 印出解析後的有效設定（憑證遮罩）＋來源
```

---

## 2. 完整範本（全部 14 個區段）

以下範本包含**每個**已知欄位。所有欄位都是可選的——不寫的欄位走
下一層或預設值。請按需刪除不需要的區段；**空檔案 `{}` 完全合法**。

```jsonc
{
  // ── 儲存／記憶域 profile（工廠輸入：選 adapter 組合） ─────────────
  "profile": {
    "kind": "memory", // "memory"（全記憶）/ "embedded"（單主機 JSON canonical store）/ "sqlite" / "postgres" / "mysql"；預設 ""（執行期決定）
    "db_path": "./.ukma/data/ukma.db", // 儲存檔案路徑（kind=sqlite 時為 SQLite 檔；kind=embedded 時為 JSON store 檔）
    "tenant_id": "tenant-dev", // 多租戶隔離；預設 "default"
    "project_id": "project-dev", // 專案隔離；預設 "default"
    "postgres_url": "", // Postgres DSN（kind=postgres 時）
    "qdrant_url": "", // Qdrant 位址（向量埠，kind=postgres 時）
    "mysql_url": "mysql://root@127.0.0.1:3306/ukma_test", // MySQL DSN（kind=mysql 時；缺 DSN 是有名稱的拒絕）
    "neo4j_url": "", // Neo4j HTTP 端點（kind=postgres 的選填圖附加元件；設定後 Graph 埠由 Neo4j 承擔，
    // 需 `--features pgqdrant,neo4jprofile`；憑證留在環境變數 UKMA_NEO4J_USER/PASSWORD/DATABASE）
  },

  // ── 靜態加密（at-rest encryption key） ───────────────────────────
  "encryption": {
    "key_env": "UKMA_ENCRYPTION_KEY", // 密鑰所在的環境變數「名稱」；預設即 UKMA_ENCRYPTION_KEY
    "key_id": "kid-1", // 密鑰識別（鑰匙輪換時記錄用）；預設 None
    "required": false, // true 時：密鑰缺席是「有報告的失敗」，不靜默降級為明文
  },

  // ── LLM 模型端點 ─────────────────────────────────────────────────
  "llm": {
    "base_url": "https://api.openai.com/v1", // OpenAI 相容端點
    "api_key_env": "UKMA_LLM_API_KEY", // API key 環境變數「名稱」
    "model": "gpt-4o-mini", // 模型名
    "timeout_secs": 120, // 請求逾時；預設 120
    "via_gateway": null, // "1" 時模型埠改走本地 gateway proxy（ADR-104）
    "gateway_key_env": "UKMA_GATEWAY_KEY", // gateway 簽發 key 環境變數「名稱」
    "gateway_port": 8787, // gateway proxy 埠；預設 8787
  },

  // ── VLM（視覺模型，影像理解用） ─────────────────────────────────
  "vlm": {
    "base_url": "https://api.openai.com/v1", // 預設 None（未設定即「unwired」）
    "api_key_env": "UKMA_VLM_API_KEY", // API key 環境變數「名稱」
    "model": "gpt-4o-mini", // 預設 "gpt-4o-mini"
  },

  // ── Embedding（遠端 API 或本地 ONNX 二選一） ────────────────────
  "embedding": {
    "base_url": null, // 遠端 API 端點（例如 OpenAI embeddings）
    "api_key_env": "UKMA_EMBED_API_KEY", // API key 環境變數「名稱」
    "model": null, // 遠端模型名
    "dimension": 1536, // 向量維度
    "onnx_model_path": null, // 本地 ONNX 路徑（model_int8.onnx）
    "onnx_tokenizer_path": null, // 本地 tokenizer 路徑（tokenizer.json）
    "onnx_models_dir": null, // 本地模型根目錄
  },

  // ── Rerank（cross-encoder 重新排序，選用） ───────────────────────
  "rerank": {
    "model_dir": null, // 已佈建的 cross-encoder 目錄
    "model": null, // 操作者選擇性啟用的 reranker 模型名
  },

  // ── 資料庫連線（gateway 開機時自動連線一次） ────────────────────
  "db": {
    "tenant_id": "tenant-dev", // 預設 "tenant-dev"
    "project_id": "project-dev", // 預設 "project-dev"
    "connections": [
      {
        "connection_id": "analytics", // 可選識別名（缺自動派生）
        "engine": "postgres", // "sqlite" / "postgres" / "mysql"（必填）
        "endpoint": "db.example.com:5432", // host:port 或 SQLite 檔案路徑（必填）
        "database": "metrics", // database/schema（SQLite 留空）
        "credential_env": "UKMA_DB_PG_PASSWORD", // 憑證環境變數「名稱」（憑證值永不落盤）
      },
    ],
  },

  // ── 遠端 gateway（嵌入式引擎之外的 remote 模式） ─────────────────
  "gateway": {
    "url": "http://127.0.0.1:8080", // 遠端 gateway URL；預設 http://127.0.0.1:8080
    "key_env": "UKMA_GATEWAY_KEY", // gateway key 環境變數「名稱」
    "port": null, // gateway proxy 埠；預設 None
  },

  // ── Hooks（host 生命週期事件的授權範圍） ─────────────────────────
  "hooks": {
    "scopes": "memory:read,memory:write", // hook 使用的 scope 清單（逗號分隔）
    "tenant_id": "tenant-dev", // 預設 "default"
    "project_id": "project-dev", // 預設 "default"
    "agent_id": null, // hook 綁定的 agent；預設 None
    "session_id": null, // hook 綁定的 session；預設 None
  },

  // ── Daemon（背景索引 daemon 的時序） ─────────────────────────────
  "daemon": {
    "poll_secs": 30, // 輪詢間隔；預設 30
    "idle_secs": 3600, // 閒置逾時（自動停止）；預設 3600
  },

  // ── 知識抽取 ─────────────────────────────────────────────────────
  "extraction": {
    "compile_model": null, // 編譯用的模型名；預設 None
  },

  // ── 媒體（OCR／轉錄） ────────────────────────────────────────────
  "media": {
    "tesseract_bin": "tesseract", // Tesseract 執行檔；預設 "tesseract"
    "base_url": null, // 媒體服務端點（預設 None）
    "api_key_env": "UKMA_MEDIA_API_KEY", // API key 環境變數「名稱」
    "model": null, // 媒體模型名；預設 None
  },

  // ── 安全（root API key 開機 bootstrap） ──────────────────────────
  "security": {
    "root_api_key_env": "UKMA_ROOT_API_KEY", // root API key 環境變數「名稱」
  },

  // ── 語言（多語檢索：CJK 分析器／變音符號折疊） ───────────────────
  "language": {
    "analyzer": "jieba", // CJK 分析器："jieba"（詞典分詞，ML-B1 預設；未設／null 亦同）／"char"（單字元，歷史行為）／"none"；非法值＝具名啟動錯誤（ML-E1）
    "folding": false, // 查詢／索引變音符號折疊（ML-B7）；預設 false
    "cross_lingual_expansion": false, // 保留：跨語言擴展（本計畫未啟用）
    "detection": null, // 保留：語言偵測開關（偵測一律執行；有效預設 true）
  },
}
```

> ⚠️ 上面的 JSON 為說明用加了註解與空值示範。**實際檔案必須是純 JSON**
> （無 `//` 註解），且**不可**出現註解中未列出的欄位——未知欄位（包含任何
> 明文憑證欄位）一律解析失敗。

### 2.1 推薦部署：sqlite「同主機、小團隊共用」

執行期工廠預設仍是專案本地的 `<cwd>/.ukma/ukma.sqlite`（init 前即可用、
`uninit` 安全）。**小團隊在同主機共用**時，官方推薦的設定檔預設是把
`db_path` 指向本機檔案系統上一個專用目錄，讓全團隊共用同一個資料庫檔；
隔離靠 `ScopeRef`（tenant/project）邏輯達成，與 Profile C 同一契約。

```jsonc
{
  "profile": {
    "kind": "sqlite",
    // 本機磁碟上的專用共用目錄（非 .ukma/、非網路磁碟、非雲端同步目錄）。
    // 目錄必須已存在：自訂 db_path 的父目錄缺席是有名稱的錯誤，不靜默 mkdir。
    "db_path": "D:\\ukma-shared\\ukma-team.sqlite", // Windows 範例
    // "db_path": "/var/lib/ukma/ukma-team.sqlite",   // Linux/macOS 範例
    // 每人／每團隊設不同的 tenant/project：預設都是 "default"，
    // 不设就会全部落进同一个 scope（等于没有隔离）。
    "tenant_id": "team-acme",
    "project_id": "default",
  },
  "encryption": {
    // 共用檔案是團隊共有的實體資產：建議啟用 at-rest 加密。
    "key_env": "UKMA_ENCRYPTION_KEY",
    "key_id": "kid-1",
    "required": true,
  },
}
```

**位置選擇規則**（依重要性）：

1. **本機檔案系統**的专用目錄——NFS/SMB 網路磁碟機上的 sqlite WAL 锁不可靠；
   避開 OneDrive/Dropbox 等雲端同步目錄（同步工具可能在寫入中途搬動 `-wal`/`-shm`）。
2. **不在任何專案的 `.ukma/` 內**——`ukma uninit` 會移除該目錄。
3. 目錄**預先建好**且所有寫入者有讀寫權限（WAL 的 sidecar 檔建在 DB 檔旁邊）。
4. 檔名 `.stem` 決定 artifact 根：`ukma-team.sqlite` → 相鄰的 `ukma-team.artifacts/`，
   两者是同一備份邊界，放在同一母目錄下一起備份。

**跨進程共用是明文支援的**：sqlite adapter 用 WAL＋`busy_timeout`（5 秒）＋
`writer` 表 fencing token，讓多個進程同时持檔而不丢写（读者與寫者並發、
争用写者排队而非 `SQLITE_BUSY`）。heavy 并发写或跨机器部署请改用 Profile C。

web-studio 的 System → configuration 頁在 kind=`sqlite` 時提供「Same-host
small-team sharing」區塊：輸入共用目錄即预填 `db_path` 為 `<dir>/ukma-team.sqlite`
（仍可手改），並列出上述检查清单。此區塊**不新增 wire 欄位**——衍生值仍以
ordinary `db_path` 经 `system.config_set` 寫入。

### 2.2 轻量单机部署：embedded（JSON canonical store）

`embedded` profile 是**轻量单机**选项：canonical metadata 与 durable outbox 存成一个
JSON 档，full-text/vector 是**衍生、可重建的投影**、持在内存（§6.4：衍生索引不是
source of truth），Graph 由 development-grade 的 JSON file store 承担，artifacts 走
filesystem。适合单进程、单写入者的本机部署。

```jsonc
{
  "profile": {
    "kind": "embedded",
    // JSON store 档路径。父目录必须已存在；档在首次 flush 时建立。
    "db_path": "D:\\ukma-embedded\\ukma.json",
    "tenant_id": "team-acme",
    "project_id": "default",
  },
}
```

**这个 profile 的诚实边界**（明文陈述、不隐藏）：

1. **单进程、单写入者**：no cross-process safety。并发／多进程部署请用 sqlite 或
   Profile C。
2. **写入选缓、`flush()` 是提交点**：canonical 写暂存内存、在 flush（整份 snapshot 的
   atomic temp+rename）才落盘。composition 把 flush 接成 **post-save commit hook**——
   每个成功的 mutating 操作后（memory 状态整批写完）flush 一次，所以每个操作都 durable，
   但**每操作重写整份档**（O(state)/操作；适合轻量部署，不适合高吞吐）。
3. **Graph 不 assert readiness**：file graph store 非 canonical-grade（没有自己的 durable
   canonical transaction／outbox），所以 build 只 assert Metadata/Outbox/FullText/Vector
   四个 canonical 埠，**不** assert Graph。
4. **没有 live document store**：`embedded` profile 的文件持久化回传 `None`（与
   postgres/mysql 同一明文状态，见 §2.3）。
5. 衍生投影（full-text/vector）重启后靠重放 outbox 重建（§6.4 架构）。

### 2.3 文件知識持久化（live document store）

文件域的 live 索引（agent 經 `document.ingest` 吃進的解析結果）預設是
**進程內記憶體**：session 中的 ingest 重啟即失憶。sqlite profile 現在提供
持久化 seam，讓文件知識與 memory 一样跨重啟存活：

- **存放位置**：ukma-server 啟動時由 `db_path` 推導 `<dir>/<stem>-documents.sqlite`
  （與 profile DB 同目錄、同 stem——`<stem>.artifacts/` 的同一 convention；共用
  `ukma-team.sqlite` 的團隊部署得到相旁的共用 store，同一備份邊界）。
- **寫入時機**：gateway 的 post-commit hook（M9-S01 durability boundary，與
  memory flush 共用同一個 hook slot）在每個成功的 mutating 操作後 flush
  committed 的文件變更（ingest / import / reindex / remove / tags / attrs）。
  flush 失敗記到 stderr、**不中斷操作**（fail-open，與 memory flush 同一 stance）。
- **啟動還原**：boot 時重放 `default/default` scope（`restore_scope`）；已刪除的
  文件靠 tombstone 保持刪除（重啟不會复活）。其他 scope 由部署端逐 scope 呼叫
  `restore_scope`（多 tenant 部署的未来工作）。
- **postgres / mysql profile**：目前回傳 `None`（live 索引維持 process-scoped）——
  各自的 document adapter 尚未落地；這是明文状态，不是 silently downgrade。
- **與 init cache 的界線**：`.ukma/documents.db`（init 掃描的解析投影）仍是
  **cache**；live store 是另一個檔案，两者不共用、不互相覆盖。

---

## 3. 逐欄環境變數對映表

環境變數是最高優先層；每個欄位都有專屬的 12-factor 變數：

| 區段.欄位                     | 環境變數                                                  | 預設值                                  |
| ----------------------------- | --------------------------------------------------------- | --------------------------------------- |
| （檔案路徑）                  | `UKMA_CONFIG` / `UKMA_USER_CONFIG`                        | `.ukma/ukma.json` / `~/.ukma/ukma.json` |
| profile.kind                  | `UKMA_PROFILE`                                            | `""`                                    |
| profile.db_path               | `UKMA_DB_PATH`                                            | `""`                                    |
| profile.tenant_id             | `UKMA_TENANT_ID`                                          | `"default"`                             |
| profile.project_id            | `UKMA_PROJECT_ID`                                         | `"default"`                             |
| profile.postgres_url          | `UKMA_PG_URL`                                             | `""`                                    |
| profile.qdrant_url            | `UKMA_QDRANT_URL`                                         | `""`                                    |
| profile.mysql_url             | `UKMA_MYSQL_URL`                                          | `""`                                    |
| profile.neo4j_url             | `UKMA_NEO4J_URL`                                          | `""`                                    |
| encryption.key_env            | （檔名本身是變數名；變數預設 `UKMA_ENCRYPTION_KEY`）      | `UKMA_ENCRYPTION_KEY`                   |
| encryption.key_id             | `UKMA_ENCRYPTION_KEY_ID`                                  | `None`                                  |
| encryption.required           | `UKMA_ENCRYPTION_REQUIRED`                                | `false`                                 |
| llm.base_url                  | `UKMA_LLM_BASE_URL`                                       | `None`                                  |
| llm.model                     | `UKMA_LLM_MODEL`                                          | `None`                                  |
| llm.timeout_secs              | `UKMA_LLM_TIMEOUT_SECS`                                   | `120`                                   |
| llm.via_gateway               | `UKMA_LLM_VIA_GATEWAY`                                    | `None`                                  |
| llm.gateway_port              | `UKMA_GATEWAY_PORT`                                       | `8787`                                  |
| llm 憑證                      | `UKMA_LLM_API_KEY`（直接）或檔案 `api_key_env` 指向的變數 | 未設定 → unwired                        |
| vlm.base_url                  | `UKMA_VLM_BASE_URL`                                       | `None`                                  |
| vlm.model                     | `UKMA_VLM_MODEL`                                          | `"gpt-4o-mini"`                         |
| vlm 憑證                      | `UKMA_VLM_API_KEY`（直接）或檔案 `api_key_env`            | 未設定                                  |
| embedding.base_url            | `UKMA_EMBED_BASE_URL`                                     | `None`                                  |
| embedding.model               | `UKMA_EMBED_MODEL`                                        | `None`                                  |
| embedding.dimension           | `UKMA_EMBED_DIMENSION`                                    | `None`                                  |
| embedding.onnx_model_path     | `UKMA_ONNX_MODEL_PATH`                                    | `None`                                  |
| embedding.onnx_tokenizer_path | `UKMA_ONNX_TOKENIZER_PATH`                                | `None`                                  |
| embedding.onnx_models_dir     | `UKMA_ONNX_MODELS_DIR`                                    | `None`                                  |
| embedding 憑證                | `UKMA_EMBED_API_KEY`（直接）或檔案 `api_key_env`          | 未設定                                  |
| rerank.model_dir              | `UKMA_RERANKER_MODEL_DIR`                                 | `None`                                  |
| rerank.model                  | `UKMA_RERANKER_MODEL`                                     | `None`                                  |
| db.tenant_id                  | `UKMA_DB_TENANT_ID`                                       | `"tenant-dev"`                          |
| db.project_id                 | `UKMA_DB_PROJECT_ID`                                      | `"project-dev"`                         |
| db.connections                | （無環境變數；僅檔案層）                                  | `[]`                                    |
| gateway.url                   | `UKMA_GATEWAY_URL`                                        | `"http://127.0.0.1:8080"`               |
| gateway.port                  | `UKMA_GATEWAY_PROXY_PORT`                                 | `None`                                  |
| gateway 憑證                  | `UKMA_GATEWAY_KEY`（直接）或檔案 `key_env`                | 未設定                                  |
| hooks.scopes                  | `UKMA_HOOK_SCOPES`                                        | `None`                                  |
| hooks.tenant_id               | `UKMA_TENANT_ID`                                          | `"default"`                             |
| hooks.project_id              | `UKMA_PROJECT_ID`                                         | `"default"`                             |
| hooks.agent_id                | `UKMA_AGENT_ID`                                           | `None`                                  |
| hooks.session_id              | `UKMA_SESSION_ID`                                         | `None`                                  |
| daemon.poll_secs              | `UKMA_DAEMON_POLL_SECS`                                   | `30`                                    |
| daemon.idle_secs              | `UKMA_DAEMON_IDLE_SECS`                                   | `3600`                                  |
| extraction.compile_model      | `UKMA_COMPILE_MODEL`                                      | `None`                                  |
| media.tesseract_bin           | `UKMA_TESSERACT_BIN`                                      | `"tesseract"`                           |
| media.base_url                | `UKMA_MEDIA_BASE_URL`                                     | `None`                                  |
| media.model                   | `UKMA_MEDIA_MODEL`                                        | `None`                                  |
| media 憑證                    | `UKMA_MEDIA_API_KEY`（直接）或檔案 `api_key_env`          | 未設定                                  |
| security 憑證                 | `UKMA_ROOT_API_KEY`（直接）或檔案 `root_api_key_env`      | 未設定                                  |

憑證解析順序一律是：**直接環境變數** → **檔案 `*_env` 指向的變數**。
兩者都未設定 = 該能力「unconfigured」（誠實狀態，不是錯誤）。

---

## 4. 四條硬規則（再強調一次）

1. **憑證只寫變數名，不寫值。** `llm.api_key`、`db.password` 這類明文
   欄位會被 `deny_unknown_fields` 直接拒收。正確寫法：
   ```json
   { "llm": { "api_key_env": "UKMA_LLM_API_KEY" } }
   ```
   然後在 shell／secret manager 裡 `export UKMA_LLM_API_KEY=sk-...`。
2. **缺檔 ≠ 錯誤。** 沒有 `.ukma/ukma.json` 時系統以「未設定」狀態執行，
   缺哪個能力哪個能力就報告 unavailable。
3. **壞檔 → 警告 + 跳過該層。** 損壞的層被 `LoadReport` 記錄（檔名＋
   原因），其餘層照常解析——不会出现「改錯欄位卻拿到莫名預設值」。
4. **舊檔已棄用。** `~/.ukma/llm.json` / `~/.ukma/db.json` 由
   `ukma config migrate` 搬入統一設定檔後即退役（線路層仍保留
   SYS-49..52 唯讀舊檔介面，供遠端操作者過渡）。

---

## 5. 修改後何時生效？

| 途徑                                      | 生效時機                                       |
| ----------------------------------------- | ---------------------------------------------- |
| 直接編輯檔案                              | **下次啟動**（runtime 元件每進程只讀一次檔案） |
| `ukma llm-setup` / `ukma db-setup` wizard | 寫入同一檔案；wizard 執行期即用新值            |
| gateway `system.config_set`（SYS-54）     | 寫檔後回傳 `restart_required: true`            |
| 環境變數                                  | 每次使用時讀取（憑證類）或下次啟動（其餘）     |

## 6. 線路操作（無 shell 存取時的遠端介面）

| 操作                                    | 權限                      | 用途                                                    |
| --------------------------------------- | ------------------------- | ------------------------------------------------------- |
| `system.config_get`（SYS-53）           | `system:read`             | 解析後有效值（13 區段）＋層級載入報告；憑證遮罩         |
| `system.config_set`（SYS-54）           | `system:manage`（冪等鍵） | 欄位層級合併部分 `UkmaConfigFile`；拒未知區段／明文憑證 |
| `system.update_configuration`（SYS-47） | `system:manage`           | **僅 runtime**：改執行中進程的 key map，不落盤          |

web-studio 的 System → Models & configuration 頁（ADR-105 統一設定檔頁面）
版面：**Status**（模型接線＋storage profile 摘要，Refresh 同時拉
`system.capabilities` 與 `system.storage_status`）→ **Read**（解析視圖，
13 區段＋層級載入報告，並預填下方編輯器）→ **Edit**（`profile` 專用
編輯表單——kind 下拉＋依 kind 條件顯示 db_path / postgres_url /
mysql_url，另附 postgres 適用的 qdrant_url 與 neo4j_url 圖附加元件欄位，
以及 sqlite 適用的「Same-host small-team sharing」共用模式區塊（輸入共用
目錄即预填 db_path，不新增 wire 欄位）；其余 12 區段為收合的 `<details>` 群組，欄位預填解析值，
空白欄位保留現值）→ **Runtime key**（標註 runtime-only）。舊的
llm.json / db.json 專屬表單已退役（其 wire 操作 SYS-49..52 保留，寫入
的正是統一設定檔的 `llm` / `db` 區段）。

---

## 7. 最小可用範本

```json
{
  "llm": {
    "base_url": "https://api.openai.com/v1",
    "model": "gpt-4o-mini",
    "api_key_env": "UKMA_LLM_API_KEY"
  }
}
```

搭配 `export UKMA_LLM_API_KEY=sk-...` 即完成模型接線；其餘全部走預設值。
