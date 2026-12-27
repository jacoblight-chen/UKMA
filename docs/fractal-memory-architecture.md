# FMA v3.0: Fractal Memory Architecture — 碎形多語言記憶管理層完整設計

> **產生日期：** 2026-06-25  
> **設計方法：** 基於 `agent_memory_algorithm.md`、`memory-layer-design.md`、`memory.md` 三份報告交叉歸納推理  
> **版本：** v3.0（全模組強化整合版）  
> **狀態：** 詳細設計提案  

---

## 需求對照總表

為確保 11 項需求完整覆蓋，以下提供需求與對應章節的快速索引：

| # | 需求 | 對應章節 | 核心方案 |
|---|------|----------|----------|
| 1 | 多國語言記憶 | §10 多語言記憶架構 + §2.2 多語言攝取管線 | BGE-M3 統一向量空間 + per-language HNSW shard + 跨語言事實合併 |
| 2 | 提取與儲存效率 | §5 檢索引擎 + §3 三層階層 | 五策略平行扇出 + RRF 融合 + HNSW 對數檢索 + Matryoshka 分維儲存 |
| 3 | 防止 Context 爆炸 | §6 Context 防爆機制 | Token 預算硬上限 + 分層壓縮 + RL 淘汰 + 記憶分頁 |
| 4 | 長期與短期記憶 | §3 三層記憶階層 + §9 記憶鞏固 | WM (工作) → EM (情節, TTL) → SM (語義, 永久) + FSRS 衰減 |
| 5 | 記憶體摺疊 | §4 記憶摺疊引擎 | MLP 重要性評分 + 三級摺疊 (PRESERVE/SUMMARIZE/FOLD) + 遞歸摺疊 |
| 6 | 主/子代理記憶管理 | §7 主代理與子代理隔離 + §9.5 技能生命週期 | 碎形架構：每個代理擁有獨立三層堆疊 + 相同 API + 技能生命週期 |
| 7 | 獨立 Context，僅傳最終結果 | §7.3 跨邊界資料傳遞 + §4.5 遞歸摺疊 | 子代理僅回傳 FoldedResult，中間步驟完全隔離 |
| 8 | 選取最有效演算法 | §17 演算法選擇理由 | 從 20+ 演算法篩選 14 個，基於量化績效+整合相容性+計算效率 |
| 9 | 詳細設計細節 | 全文 18 章 | 資料結構 + 數學公式 + 參數 + 邊界條件 + 複雜度 |
| 10 | Markdown + Mermaid | 全文 | 所有圖形使用 Mermaid 語法 |
| 11 | 輸出至指定路徑 | 本檔案 | `reports/new_agent_memory_design.md` |

---

## 目錄

1. [設計動機與核心隱喻](#1-設計動機與核心隱喻)
2. [全域架構總覽](#2-全域架構總覽)
3. [三層記憶階層](#3-三層記憶階層)
4. [記憶摺疊引擎](#4-記憶摺疊引擎)
5. [多策略檢索與召回引擎](#5-多策略檢索與召回引擎)
6. [Context 防爆機制](#6-context-防爆機制)
7. [主代理與子代理碎形隔離](#7-主代理與子代理碎形隔離)
8. [信任與安全層](#8-信任與安全層)
9. [記憶鞏固與背景維護](#9-記憶鞏固與背景維護)
    - [9.1 八階段鞏固流水線](#91-八階段鞏固流水線)
    - [9.2 FSRS 記憶衰減與穩定性](#92-fsrs-記憶衰減與穩定性來源memarchitect)
    - [9.3 熵觸發清理](#93-熵觸發清理來源memarchitect)
    - [9.4 記憶再鞏固更新](#94-記憶再鞏固更新來源memory-reconsolidation-理論)
    - [9.5 Agent Skills Lifecycle — 技能生命週期](#95-agent-skills-lifecycle--技能生命週期程序記憶)
10. [多語言記憶架構](#10-多語言記憶架構)
11. [完整流程步驟](#11-完整流程步驟)
12. [核心資料結構](#12-核心資料結構)
13. [數學公式彙整](#13-數學公式彙整)
14. [參數配置總表](#14-參數配置總表)
15. [邊界條件與異常處理](#15-邊界條件與異常處理)
16. [時間複雜度與資源估算](#16-時間複雜度與資源估算)
17. [演算法選擇理由](#17-演算法選擇理由)
18. [附錄：實作藍圖與監控](#18-附錄實作藍圖與監控)

---

## 1. 設計動機與核心隱喻

### 1.1 現有系統的結構性缺口

從三份報告的分析中提煉出以下未被任何單一系統同時解決的缺口：

| 缺口 | 描述 | 現有最佳嘗試 | 不足之處 |
|------|------|-------------|----------|
| **子代理失憶** | Subagent 執行過程無獨立記憶，中間推理全部污染主代理 context | HAMMER 提供 agentic self-management | 未設計多代理間的記憶隔離邊界 |
| **缺乏語義摺疊** | 現有壓縮多為被動 token 截斷，缺少將多層軌跡主動"摺疊"為高階摘要的機制 | Learned Importance Scoring (三級壓縮) | 僅作用於單層對話，不支援遞歸層級摺疊 |
| **檢索-儲存耦合斷裂** | 檢索與儲存策略各自獨立，儲存策略不因檢索效用回饋而調整 | MEMTIER (PPO 權重訓練) | 實驗顯示 PPO 對權重影響不顯著 |
| **跨代理信任傳播** | 記憶來源可信度無法跨代理傳播與隨深度衰減 | SuperLocalMemory (Bayesian Trust) | 僅限單層代理，無嵌套深度概念 |
| **多語言記憶碎片化** | 不同語言的同義事實被視為獨立記憶，導致檢索召回不全與儲存冗餘 | — | 尚無系統原生支援跨語言記憶對齊 |

### 1.2 FMA 核心隱喻：碎形（Fractal）

FMA 的核心設計哲學來自碎形幾何的自我相似性——**無論放大到哪個尺度，結構模式保持不變**：

```mermaid
graph TB
    subgraph "Fractal Self-Similarity 碎形自我相似"
        subgraph "Level 0: Main Agent"
            MA_STACK["完整記憶堆疊<br/>WM (4K) + EM + SM<br/>+ Folder + Trust + Retrieval"]
        end
        subgraph "Level 1: Subagent A"
            SA_STACK["縮放記憶堆疊<br/>WM (1K) + EM<br/>+ Folder + Trust + Retrieval"]
        end
        subgraph "Level 2: Subagent B"
            SB_STACK["再縮放記憶堆疊<br/>WM (512) + EM<br/>+ Folder + Trust + Retrieval"]
        end
    end

    MA_STACK -->|派發任務 + 接收摺疊結果| SA_STACK
    SA_STACK -->|派發子任務 + 接收摺疊結果| SB_STACK

    style MA_STACK fill:#1a1a2e,stroke:#e94560,color:#fff
    style SA_STACK fill:#16213e,stroke:#0f3460,color:#fff
    style SB_STACK fill:#0f3460,stroke:#533483,color:#fff
```

每個代理層級使用完全相同的記憶管理介面與資料結構，僅容量與 TTL 隨深度等比縮放：

$$B(d) = \max\left(4\text{K}, \frac{128\text{K}}{4^d}\right)$$

$$T_{\text{TTL}}(d) = \max\left(1\text{hr}, \frac{72\text{hr}}{2^d}\right)$$

### 1.3 五大設計原則

| 原則 | 名稱 | 說明 |
|------|------|------|
| P1 | **碎形隔離 (Fractal Isolation)** | 每個代理擁有獨立的三層記憶堆疊，子代理僅回傳摺疊後的最終結果 |
| P2 | **摺疊即壓縮 (Fold-as-Compress)** | 記憶摺疊是遞歸的語義壓縮，非單純截斷 |
| P3 | **檢索驅動儲存 (Retrieval-Driven Storage)** | 儲存策略由下游檢索效用回饋在線調整 |
| P4 | **信任隨深度衰減 (Trust-by-Depth)** | 記憶可信度隨代理嵌套深度自然衰減 |
| P5 | **語言感知原生 (Language-Native)** | 多語言支援內建於每個記憶層級，非附加模組 |

---

## 2. 全域架構總覽

### 2.1 系統全景圖

```mermaid
graph TB
    subgraph "FMA System Architecture 全域架構"
        direction TB

        subgraph "Input Layer 輸入層"
            UI[使用者輸入] --> LD[語言偵測器<br/>lingua-py<br/>ISO 639-3]
            LD --> MLE[多語言嵌入<br/>BGE-M3 1024d<br/>Matryoshka]
        end

        subgraph "Main Agent 主代理 (depth=0)"
            direction TB
            MAIN_API[Memory API<br/>search/store/update/forget/fold]

            subgraph "Three-Tier Stack"
                MAIN_WM["Tier 1: Working Memory<br/>In-Context, ≤4K tokens, 0ms"]
                MAIN_EM["Tier 2: Episodic Memory<br/>Vector+Graph, TTL=72hr, ~15ms"]
                MAIN_SM["Tier 3: Semantic Memory<br/>Graph+Rel, Permanent, ~50ms"]
            end

            MAIN_FLDR[Memory Folder<br/>MLP 20K params<br/>三級摺疊引擎]
            MAIN_RET[Retrieval Engine<br/>五策略扇出+RRF融合]
            MAIN_TRUST[Trust Manager<br/>Bayesian+Kalman<br/>深度衰減]
        end

        subgraph "Subagent Sandboxes 子代理沙箱 (depth=1,2...)"
            SUB1["Subagent A<br/>WM(1K)+EM<br/>獨立堆疊"]
            SUB2["Subagent B<br/>WM(512)+EM<br/>獨立堆疊"]
        end

        subgraph "Storage Backends 混合儲存後端"
            VEC[(Vector Store<br/>Qdrant HNSW<br/>per-language shard)]
            GPH[(Graph Store<br/>Kuzu Property Graph<br/>PPR traversal)]
            REL[(Relational Store<br/>SQLite+FTS5<br/>metadata+fulltext)]
            KVC[(KV Cache<br/>Q4 safetensors<br/>persistent context)]
            TRANS_CACHE[(Translation Cache<br/>LRU+TTL<br/>cross-lingual)]
        end

        subgraph "Background Daemons 背景守護程式"
            CONSOL[Consolidation Daemon<br/>8-phase pipeline<br/>cross-lingual alignment]
            CLEANUP[Cleanup Daemon<br/>FSRS decay+entropy<br/>TTL expiration]
        end

        MLE --> MAIN_API
        MAIN_API --> MAIN_WM
        MAIN_API --> MAIN_RET
        MAIN_RET --> MAIN_EM
        MAIN_RET --> MAIN_SM
        MAIN_WM <--> MAIN_FLDR
        MAIN_EM <--> MAIN_FLDR
        MAIN_FLDR <-->|摺疊結果| SUB1
        SUB1 <-->|摺疊結果| SUB2

        MAIN_EM --> VEC
        MAIN_EM --> GPH
        MAIN_SM --> GPH
        MAIN_SM --> REL
        MAIN_WM -.-> KVC

        CONSOL --> MAIN_EM
        CONSOL --> MAIN_SM
        CLEANUP --> MAIN_EM
    end

    style MAIN_WM fill:#1a1a2e,stroke:#00ff88,color:#fff
    style MAIN_EM fill:#16213e,stroke:#00a8ff,color:#fff
    style MAIN_SM fill:#0f3460,stroke:#e94560,color:#fff
```

### 2.2 多語言攝取管線（Multilingual Ingestion Pipeline）

所有記憶進入系統前必經此管線，確保語言標記與跨語言對齊在源頭完成：

```mermaid
graph LR
    subgraph "Multilingual Ingestion Pipeline"
        RAW[原始輸入文字] --> DETECT[Language Detector<br/>lingua-py/fastText<br/>支援 100+ 語言]
        DETECT --> TOKENIZE[Language-Aware Tokenizer<br/>jieba / fugashi / kiwipiepy / farasa<br/>+ mixed-script per-segment]
        TOKENIZE --> EMBED[Multilingual Embedding<br/>BGE-M3 1024d<br/>Matryoshka 可分維]
        EMBED --> ALIGN[Cross-Lingual Alignment<br/>語言不變表徵<br/>cos_sim 語言對校準]
        ALIGN --> TAG[Language Tagging<br/>ISO 639-3 標記<br/>language 欄位寫入]
        TAG --> STORE[路由至混合儲存後端<br/>per-language HNSW shard]
    end

    subgraph "Post-Ingestion: Cross-Lingual Fact Merging"
        MERGE_DETECT[跨語言同義偵測<br/>cos_sim > θ_lang<br/>AND entity match]
        MERGE_DETECT --> MERGE_ACTION{合併策略}
        MERGE_ACTION -->|同義| LINK_EDGE[建立 cross_lingual 邊<br/>保留各語言原始表述]
        MERGE_ACTION -->|矛盾| FLAG_CONFLICT[標記跨語言衝突<br/>附來源語言+信心]
    end
```

**管線各階段延遲預算：**

| 階段 | 延遲 | 技術 |
|------|------|------|
| 語言偵測 | <1ms | lingua-py (99.5% 準確度) |
| 分詞處理 | <2ms | jieba / fugashi / kiwipiepy / farasa + per-segment mixed-script |
| 多語言嵌入 | <50ms | BGE-M3 on GPU / <200ms CPU |
| 跨語言對齊 | <5ms | 質心比較 |
| 語言標記 | <1ms | 結構化寫入 |
| **總計** | **<60ms (GPU) / <210ms (CPU)** | — |

### 2.3 核心資料流（Data Flow）

```mermaid
sequenceDiagram
    participant User as 使用者
    participant Lang as 語言層
    participant WM as Working Memory
    participant RET as 檢索引擎
    participant EM as Episodic Memory
    participant SM as Semantic Memory
    participant FLD as 摺疊引擎
    participant SUB as 子代理
    participant BG as 背景守護程式

    User->>Lang: 輸入訊息
    Lang->>Lang: 語言偵測 + 嵌入
    Lang->>WM: 標記語言的 MemoryBlock

    Note over WM: Phase 1: Context Assembly
    WM->>RET: memory_search(query, language_filter)
    RET->>EM: 向量 + 圖 + 時間 + 關鍵詞 + 跨語言
    RET->>SM: 圖查詢 + 向量驗證
    RET-->>WM: RRF 融合 + Cross-Encoder 重排序

    Note over WM: Phase 2: 子代理決策
    alt 需要子代理
        WM->>SUB: 派發任務 (僅傳任務描述)
        SUB->>SUB: 獨立 WM+EM+FLD 執行
        SUB->>FLD: 摺疊執行軌跡
        FLD-->>SUB: FoldedResult
        SUB-->>WM: 僅回傳摺疊結果
    end

    Note over WM: Phase 3: 回應生成
    WM->>User: 生成回應

    Note over WM: Phase 4: 記憶儲存（非同步）
    WM->>EM: 儲存本回合 Episode
    WM->>FLD: MLP 重要性評分 + 摺疊決策

    Note over BG: Phase 5: 背景鞏固（非同步）
    BG->>EM: FSRS 衰減檢查
    BG->>SM: 跨情節事實提取 + 跨語言對齊
    BG->>EM: TTL 過期清理
```

---

## 3. 三層記憶階層

### 3.1 階層總覽

```mermaid
graph TB
    subgraph "Three-Tier Memory Hierarchy 三層記憶階層"
        subgraph "Tier 1: Working Memory 工作記憶"
            WM_BOX["📍 位置: In-Context (LLM Prompt)<br/>📦 容量: 動態, ≤4K tokens (主代理)<br/>⏱️ 生命週期: 單次推論, 每回合重建<br/>⚡ 存取: 0ms<br/>📝 內容: 任務狀態 + 工具輸出 + 最近訊息 + 活躍上下文<br/>🌐 語言: 即時偵測標記"]
        end

        subgraph "Tier 2: Episodic Memory 情節記憶"
            EM_BOX["📍 位置: Vector Store + Graph Store<br/>📦 容量: 百萬級 Episodes<br/>⏱️ 生命週期: TTL 72hr (主代理) / 1hr (子代理)<br/>⚡ 存取: ~10-50ms<br/>📝 內容: 完整對話回合 + 任務執行軌跡 + 工具調用<br/>🌐 語言: 原始語言保留 + cross_lingual_links"]
        end

        subgraph "Tier 3: Semantic Memory 語義記憶"
            SM_BOX["📍 位置: Graph Store + Relational Store<br/>📦 容量: 無限制 (磁碟上限)<br/>⏱️ 生命週期: 永久 (含版本控制)<br/>⚡ 存取: ~50-200ms<br/>📝 內容: 鞏固事實 + 偏好 + 實體知識 + 技能模式<br/>🌐 語言: 主要語言 + translations[] 多語言翻譯陣列"]
        end
    end

    WM_BOX -->|"Eviction + Summarize"| EM_BOX
    EM_BOX -->|"Consolidation + Promotion"| SM_BOX
    SM_BOX -. "Demotion / stale" .-> EM_BOX
```

### 3.2 Tier 1: 工作記憶 (Working Memory, WM)

**類比：** CPU L1 Cache / 人類工作記憶（$7 \pm 2$ chunks）

| 屬性 | 規格 |
|------|------|
| **位置** | LLM prompt 內（in-context） |
| **容量公式** | $\text{WM}_{\text{budget}} = B(d) \times 0.60$，主代理 $\approx 73\text{K tokens}$ |
| **生命週期** | 單次推論呼叫，每回合重建 |
| **存取延遲** | 0ms（已在 context 中） |
| **區塊上限** | 每回合最多新增 $K=5$ 個 MemoryBlock |
| **壓縮觸發** | token 使用率達 80% |

**MemoryBlock 結構（含語言擴展）：**

```json
{
  "block_id": "wm:task:uuid",
  "type": "task_state | tool_output | recent_message | active_context | folded_result",
  "content": "...",
  "language": "zh-Hant",
  "token_count": 145,
  "priority": 0.92,
  "created_at": "2026-06-25T10:30:00Z",
  "expires_after_turns": 3,
  "dependencies": ["wm:tool:uuid"],
  "source_agent_depth": 0,
  "trust_score": 0.95
}
```

### 3.3 Tier 2: 情節記憶 (Episodic Memory, EM)

**類比：** CPU L2/L3 Cache / 人類情節記憶

| 屬性 | 規格 |
|------|------|
| **位置** | Vector Store（主要）+ Graph Store（關聯） |
| **容量** | 百萬級 Episodes，軟上限 100 萬 |
| **生命週期** | $T_{\text{TTL}}(d)$，主代理 72hr，子代理 1hr |
| **存取延遲** | ~10–50ms（HNSW + PPR） |
| **儲存粒度** | Matryoshka 512d（平衡精度與效能） |
| **語言處理** | 保留原始語言，跨語言相似情節建立 `cross_lingual` 邊 |

**Episode 結構（含語言與摺疊擴展）：**

```json
{
  "episode_id": "ep:conv:sess42:turn7",
  "session_id": "sess42",
  "agent_id": "agent:main",
  "agent_depth": 0,
  "language": "en",
  "timestamp": "2026-06-25T10:30:00Z",
  "decay_lambda": 0.05,
  "type": "conversation_turn | tool_execution | reflection | folded_subagent",
  "summary": "User asked about ML resources...",
  "full_text": "...",
  "key_entities": ["machine_learning", "CS229", "Alice"],
  "key_facts": [
    {"fact": "Alice is a beginner in ML", "confidence": 0.95},
    {"fact": "Alice prefers video lectures", "confidence": 0.87}
  ],
  "outcome": "success | partial | failure",
  "importance_score": 0.73,
  "fold_level": 0,
  "parent_episode_id": null,
  "cross_lingual_links": ["ep:conv:sess99:turn3"],
  "provenance": {
    "source_session": "sess42",
    "source_agent_id": "agent:main",
    "source_agent_depth": 0,
    "creation_context": "user_preference_extraction"
  },
  "graph_links": [
    {"target": "entity:alice", "relation": "involves"},
    {"target": "ep:conv:sess42:turn3", "relation": "follows"}
  ],
  "trust_score": 0.85
}
```

### 3.4 Tier 3: 語義記憶 (Semantic Memory, SM)

**類比：** 硬碟 / 人類語義記憶

| 屬性 | 規格 |
|------|------|
| **位置** | Graph Store（主要）+ Relational Store + Vector Store |
| **容量** | 無限制 |
| **生命週期** | 永久（版本控制 + 矛盾追蹤） |
| **存取延遲** | ~50–200ms |
| **儲存粒度** | Matryoshka 1024d（最高精度） |
| **語言處理** | 主要語言 + `translations[]` 陣列，支援跨語言事實查詢 |

**SemanticFact 結構（含多語言擴展）：**

```json
{
  "fact_id": "fact:user_alice:pref_learning",
  "subject": "entity:user:alice",
  "predicate": "has_preference",
  "object": "video_lectures",
  "language": "en",
  "confidence": 0.87,
  "evidence_chain": ["ep:conv:sess42:turn7", "ep:conv:sess43:turn2"],
  "contradicted_by": [],
  "translations": [
    {"language": "zh-Hant", "object": "影片講座", "confidence": 0.92},
    {"language": "ja", "object": "ビデオ講義", "confidence": 0.88}
  ],
  "version": 3,
  "created_at": "2026-06-10T14:00:00Z",
  "last_verified_at": "2026-06-25T10:30:00Z",
  "staleness_threshold_days": 30,
  "source_agent_depth": 0,
  "embedding": [0.023, -0.145, "..."]
}
```

### 3.5 層間轉換閘門（Transition Gate）

```mermaid
stateDiagram-v2
    [*] --> WorkingMemory: 新經驗輸入

    WorkingMemory --> EpisodicMemory: Eviction (token 壓力)
    WorkingMemory --> EpisodicMemory: 回合結束儲存

    EpisodicMemory --> Deleted: FSRS R < 0.3
    EpisodicMemory --> Compressed: FSRS 0.3 ≤ R < 0.7
    EpisodicMemory --> EpisodicMemory: FSRS R ≥ 0.7 (保留)

    Compressed --> SemanticMemory: 跨情節信心 ≥ 0.65<br/>+ 出現次數 ≥ 3
    Compressed --> EpisodicMemory: 信心不足 (保留於 EM)

    SemanticMemory --> EpisodicMemory: 過時 (stale)<br/>觸發重新驗證
    SemanticMemory --> SemanticMemory: 版本更新
```

**轉換分數公式：**

$$S_{\text{promote}} = 0.30 \cdot \mathbb{1}[\text{age} > TTL] + 0.30 \cdot \min\left(\frac{\text{recurrence}}{3}, 2.0\right) + 0.20 \cdot \text{importance} + 0.20 \cdot \text{user\_signal}$$

- $\text{recurrence}$：相同事實出現在獨立情節的次數
- $\text{user\_signal}$：使用者明確的正向回饋 → 1.0，負向 → 0.0，無信號 → 0.5
- 閾值：$S_{\text{promote}} \geq 0.65$ 觸發提升

---

## 4. 記憶摺疊引擎

### 4.1 摺疊概念與資料流

記憶摺疊（Memory Folding）是 FMA 的核心創新，將多層執行軌跡遞歸壓縮為單一高階摘要節點：

```mermaid
graph TB
    subgraph "Before Folding: 子代理執行軌跡"
        S1["Step 1: 搜尋相關檔案<br/>importance=0.2"] --> S2["Step 2: 讀取檔案內容<br/>importance=0.3"]
        S2 --> S3["Step 3: 分析語法樹<br/>importance=0.4"]
        S3 --> S4["Step 4: 發現 3 個型別錯誤<br/>importance=0.85"]
        S4 --> S5["Step 5: 修復錯誤代碼<br/>importance=0.9"]
        S5 --> S6["Step 6: 執行型別檢查<br/>importance=0.8"]
        S6 --> S7["Step 7: 測試通過<br/>importance=0.75"]
    end

    subgraph "After Folding: 摺疊結果"
        FOLDED["📁 FoldedResult (fold_level=1)<br/>Summary: 修復了 utils.ts 中 3 個型別錯誤<br/>Key Facts: 錯誤位於 L45/L78/L102, 使用 strictNullChecks<br/>Outcome: success<br/>Trust: 0.88<br/>Token Cost: 145 (原始: ~2400, 壓縮比 16.5:1)"]
    end

    S7 -->|摺疊| FOLDED

    style S4 fill:#ff6b35,color:#fff
    style S5 fill:#ff6b35,color:#fff
    style S6 fill:#ffaa00,color:#000
    style S7 fill:#ffaa00,color:#000
    style FOLDED fill:#00ff88,color:#000
```

### 4.2 三級摺疊策略

摺疊引擎的核心是基於 Learned Importance Scoring 的三級決策，但擴展為支援遞歸層級：

| 決策 | 條件 | 動作 | 壓縮比 | Token 節省 |
|------|------|------|--------|-----------|
| **PRESERVE** | $s > \theta_{\text{high}}$ (0.7) | 完整保留原始內容，不壓縮 | 1:1 | 0% |
| **SUMMARIZE** | $\theta_{\text{low}} < s \leq \theta_{\text{high}}$ (0.3–0.7) | 使用輕量 LLM 生成一句摘要 + 保留關鍵事實 | ~5:1 | ~80% |
| **FOLD** | $s \leq \theta_{\text{low}}$ (0.3) | 多節點摺疊為單一 FoldedNode，僅保留結論與關鍵事實 | ~20:1 | ~95% |

### 4.3 重要性評分 MLP

使用輕量 20K 參數 MLP（來源：Learned Importance Scoring，Recall 0.786 @ 77% token saving）：

**網路結構：**

$$f_\theta(x) = W_3 \cdot \text{ReLU}(W_2 \cdot \text{ReLU}(W_1 \cdot x + b_1) + b_2) + b_3$$

| 層 | 維度 | 參數數 |
|----|------|--------|
| 輸入層 | 22 維特徵向量 | — |
| 隱藏層 1 | 128 神經元, ReLU | $22 \times 128 + 128 = 2{,}944$ |
| 隱藏層 2 | 128 神經元, ReLU | $128 \times 128 + 128 = 16{,}512$ |
| 輸出層 | 1 神經元, Sigmoid | $128 \times 1 + 1 = 129$ |
| **總參數** | — | **≈ 19,585 ≈ 20K** |

**22 維特徵向量組成：**

| 特徵組 | 維度 | 特徵 |
|--------|------|------|
| 語義 | 5 | 訊息長度、token 數、TF-IDF 稀有度、語義密度、查詢餘弦相似度 |
| 結構 | 6 | 角色類型、session 位置、含程式碼區塊、工具調用數、檔案路徑數、URL 數 |
| 時間 | 5 | 時間戳、距 session 開始時間、距前條訊息時間差、預估 session 長度、剩餘回合數 |
| 互動 | 6 | 曾被參照、被參照次數、情緒極性、含問句、含指令關鍵字、錯誤指示器 |

**損失函數（二元交叉熵）：**

$$\mathcal{L} = -\frac{1}{N} \sum_{i=1}^{N} \left[ y_i \log \hat{y}_i + (1-y_i) \log(1-\hat{y}_i) \right]$$

其中 $y_i = 1$ 表示該記憶在後續回合中被重新參照。

**效能特徵：**

| 指標 | 數值 |
|------|------|
| 推論延遲 | <3ms per message（純 CPU） |
| 模型大小 | ~88KB（FP32） |
| 訓練時間 | <2 秒（Apple Silicon, 200 sessions） |
| Recall @ 77% token saving | 0.786 |
| Task-relevant info retention | 89.8% |

### 4.4 摺疊安全網（不可摺疊規則）

以下節點**強制標記為 PRESERVE**，覆寫 MLP 決策：

| 規則 ID | 條件 | 說明 |
|---------|------|------|
| R1 | 包含使用者明確指令 | 防止遺失使用者意圖 |
| R2 | 包含錯誤訊息或除錯上下文 | 保留診斷資訊 |
| R3 | 包含安全策略/系統提示詞/權限規則 | 防止安全漏洞 |
| R4 | 當前正在執行的任務狀態 | 避免打斷活躍任務 |
| R5 | 跨語言關鍵節點 | 多語言共同參照的事實節點，防止跨語言連結斷裂 |
| R6 | 使用者明確標記為重要 | 使用者主動 pin 的記憶 |

### 4.5 遞歸摺疊流程（子代理 → 主代理）

```mermaid
sequenceDiagram
    participant Main as 主代理 (depth=0)
    participant Sub as 子代理 (depth=1)
    participant SubWM as 子代理 WM
    participant SubEM as 子代理 EM
    participant Folder as 摺疊引擎

    Main->>Sub: 派發任務「分析 utils.ts 的型別錯誤」

    rect rgb(22, 33, 62)
        Note over Sub,SubEM: 子代理獨立執行（完全隔離）
        Sub->>SubWM: Step 1: 搜尋檔案
        Sub->>SubWM: Step 2: 讀取內容
        Sub->>SubWM: Step 3: 分析語法樹
        Sub->>SubWM: Step 4: 發現 3 個錯誤
        Sub->>SubWM: Step 5: 修復錯誤
        Sub->>SubWM: Step 6: 型別檢查
        Sub->>SubWM: Step 7: 測試通過
        Sub->>SubEM: 儲存各步驟至本地 EM
    end

    Sub->>Folder: 請求摺疊執行軌跡
    Folder->>Folder: MLP 評分各步驟重要性
    Folder->>Folder: Step 1-3: FOLD (低)
    Folder->>Folder: Step 4-5: PRESERVE (高)
    Folder->>Folder: Step 6-7: SUMMARIZE (中)
    Folder->>Folder: 合併為 FoldedResult

    Folder-->>Sub: FoldedResult (145 tokens)
    Sub-->>Main: ✅ 僅回傳摺疊結果:<br/>「修復 utils.ts 中 3 個型別錯誤，型別檢查通過」

    Note over Main,Sub: ❌ Step 1-7 中間過程<br/>絕不進入主代理 context
```

### 4.6 摺疊層級衰減

摺疊後的記憶節點攜帶 `fold_level` 屬性，每次被進一步摺疊時層級遞增。信任分數隨摺疊層級衰減：

$$\text{trust}_{\text{folded}} = \text{trust}_{\text{original}} \times \exp(-\kappa \cdot \text{fold\_level})$$

其中 $\kappa = 0.15$（摺疊層級衰減係數）。

| fold_level | 信任保留率 | 說明 |
|------------|-----------|------|
| 0（原始） | 100% | 未摺疊 |
| 1 | 86.1% | 一次摺疊 |
| 2 | 74.1% | 二次摺疊（子代理的摺疊結果再被摺疊） |
| 3 | 63.8% | 深層摺疊 |

### 4.7 多語言摺疊策略

多語言場景下的摺疊需額外考量語言邊界：

```mermaid
graph TB
    subgraph "Multilingual Folding Strategies"
        INPUT[多語言情節集合] --> CLASSIFY{語言分佈分析}

        CLASSIFY -->|單一語言| MONO[語言隔離摺疊<br/>標準三級摺疊<br/>保留原始語言]
        CLASSIFY -->|多語言同事件| CROSS[跨語言摘要摺疊<br/>以主要語言生成摘要<br/>附帶其他語言關鍵事實]
        CLASSIFY -->|翻譯/轉換情節| BRIDGE[語言橋接保留<br/>強制 PRESERVE<br/>標記 cross_lingual_bridge]
    end
```

**跨語言摺疊後的 FoldedResult 結構：**

```json
{
  "summary": {
    "primary": {"language": "zh-Hant", "text": "使用者 Alice 偏好影片學習方式"},
    "secondary": [
      {"language": "en", "text": "User Alice prefers video-based learning"},
      {"language": "ja", "text": "ユーザー Alice は動画学習を好む"}
    ]
  },
  "key_facts": [
    {"fact": "Alice 的學習風格偏好為影片", "confidence": 0.92}
  ],
  "dominant_language": "zh-Hant",
  "language_distribution": {"zh-Hant": 0.6, "en": 0.3, "ja": 0.1},
  "fold_level": 1,
  "trust_score": 0.88
}
```

---

## 5. 多策略檢索與召回引擎

### 5.1 五策略平行扇出

每次記憶查詢同時觸發五種檢索策略（含跨語言）：

```mermaid
graph TB
    Q[Query 查詢 q] --> QE[Query Embedding<br/>BGE-M3 多語言嵌入]
    Q --> QP[Query Parsing<br/>過濾條件 + 語言 Lq 解析]

    QE --> VEC[策略1: Vector Search<br/>HNSW 語義相似度<br/>per-language shard + cross-lingual centroid]
    QE --> GPH[策略2: Graph Traversal<br/>PPR with personalized seeds<br/>含 cross_lingual 邊]
    QP --> TMP[策略3: Temporal Range Scan<br/>時間範圍掃描<br/>decay-weighted]
    QP --> KWD[策略4: Keyword Match<br/>BM25 + FTS5<br/>多語言分詞]
    QP --> XLL[策略5: Cross-Lingual Lookup<br/>跨語言事實查詢<br/>翻譯快取 + 語義對齊]

    VEC --> FUSION[Result Fusion]
    GPH --> FUSION
    TMP --> FUSION
    KWD --> FUSION
    XLL --> FUSION

    FUSION --> RRF["RRF 融合<br/>k=60<br/>S(d) = Σ 1/(60+rank_m(d))"]
    RRF --> BOOST["加權調整<br/>× importance^α<br/>× recency^β<br/>× trust^γ<br/>× lang_match^ε"]
    BOOST --> RERANK["Cross-Encoder Rerank<br/>bge-reranker-v2-m3<br/>多語言重排序"]
    RERANK --> DETAIL["Progressive Detail Selection<br/>依匹配強度選擇細節層級"]
    DETAIL --> OUT[最終結果輸出]
```

### 5.2 各策略數學公式

#### 5.2.1 向量相似度搜尋

$$\text{sim}_{\text{vec}}(m, q) = \cos(\text{embed}(m), \text{embed}(q))$$

使用 HNSW 索引（$M=16$, $\text{ef\_construction}=200$, $\text{ef\_search}=64$）。

#### 5.2.2 圖遍歷（PPR + 語義）

**種子權重：**

$$w_{\text{seed}}(n) = \sin^2(n, q)$$

**PPR 迭代（最大 200 次，$\alpha = 0.6$）：**

$$r_j^{(t+1)} = (1-\alpha) v_j + \alpha \sum_i r_i^{(t)} P_{ij} + \alpha S^{(t)} v_j$$

其中 $P_{ij}$ 為經邊權重正規化的轉移機率，$S^{(t)}$ 為匯總的無出邊節點質量。

**最終圖得分：**

$$\text{score}_{\text{graph}}(n) = 0.1 \cdot \text{ppr}(n) + 1.0 \cdot \text{sim}(n, q)$$

**樞紐抑制（Hub Dampening）：**

$$w_{\text{dampened}} = w_{\text{base}} \cdot \min\left(1.0, \frac{50}{\text{degree}}\right)$$

#### 5.2.3 時間衰減加權

$$\text{recency}(m) = \begin{cases} 1.0 & \text{if BM25}_{\text{raw}}(m, q) > 2.0 \\ \exp(-\lambda \cdot \Delta t_{\text{days}}) & \text{otherwise} \end{cases}$$

其中 $\lambda = 0.05$（預設日衰減常數）。

#### 5.2.4 關鍵詞匹配（BM25 + FTS5）

$$\text{BM25}(D, Q) = \sum_{i=1}^{n} \text{IDF}(q_i) \cdot \frac{f(q_i, D) \cdot (k_1 + 1)}{f(q_i, D) + k_1 \cdot (1 - b + b \cdot \frac{|D|}{\text{avgdl}})}$$

其中 $k_1 = 1.5$, $b = 0.75$。

#### 5.2.5 跨語言查詢

**跨語言相似度：**

$$\text{sim}_{\text{xling}}(m, q) = \begin{cases} \cos(\text{embed}(m), \text{embed}(q)) & \text{if } L_m = L_q \\ \cos(\text{embed}(m), \text{embed}(q)) \cdot \omega_{\text{align}}(L_m, L_q) & \text{if } L_m \neq L_q \end{cases}$$

**語言對齊權重：**

$$\omega_{\text{align}}(L_a, L_b) = \min\left(1.0, \frac{\text{align\_score}(L_a, L_b)}{\theta_{\text{align}}}\right), \quad \theta_{\text{align}} = 0.85$$

**跨語言 BM25（利用事實翻譯）：**

$$\text{BM25}_{\text{xling}}(D, Q) = \max_{t \in \text{translations}(D) \cup \{D_{\text{original}}\}} \text{BM25}(t, Q)$$

### 5.3 RRF 融合

$$S_{\text{RRF}}(d) = \sum_{m \in \{\text{vec}, \text{graph}, \text{temp}, \text{kwd}, \text{xling}\}} \frac{1}{k_{\text{RRF}} + \text{rank}_m(d)}, \quad k_{\text{RRF}} = 60$$

### 5.4 最終排序分數

$$\text{final\_score}(m) = S_{\text{RRF}}(m) \times \text{importance}(m)^{\alpha} \times \text{recency}(m)^{\beta} \times \text{trust}(m)^{\gamma} \times \text{novelty\_bonus}^{\delta} \times \text{lang\_match}(m, q)^{\epsilon}$$

其中 $\alpha = 1.0, \beta = 0.5, \gamma = 0.8, \delta = 0.2, \epsilon = 0.6$。

**語言匹配加權：**

$$\text{lang\_match}(m, q) = \begin{cases} 1.0 & \text{if } L_m = L_q \\ \lambda_{\text{lang}} & \text{if 存在跨語言翻譯對齊} \\ \lambda_{\text{lang}} \cdot 0.5 & \text{otherwise} \end{cases}, \quad \lambda_{\text{lang}} = 0.85$$

### 5.5 漸進式細節選擇

| 匹配強度 | 細節層級 | Token 成本（約） |
|----------|----------|-----------------|
| 高（>0.9） | 完整文字 + 元數據 | 500–2000 |
| 中（0.7–0.9） | 摘要 + 關鍵事實 | 100–300 |
| 低（0.5–0.7） | 僅關鍵事實 | 30–80 |
| 邊緣（<0.5） | 僅標題 + 日期 | 10–20 |

---

## 6. Context 防爆機制

### 6.1 Token 預算模型

```mermaid
graph LR
    subgraph "Token Budget Allocation"
        TOTAL["總預算<br/>B(d) = max(4K, 128K/4^d)"]
        TOTAL --> WM["Working Memory<br/>60%"]
        TOTAL --> CORE["Core Blocks<br/>25%"]
        TOTAL --> RING["Message Ring<br/>15%"]
    end
```

**主代理（d=0, 128K context）：**

| 區塊 | 比例 | Token 數 |
|------|------|----------|
| System Prompt | 固定 | ~2K |
| Output Reserve | 固定 | ~4K |
| Working Memory | 60% | ~73K |
| Core Blocks | 25% | ~30K |
| Message Ring | 15% | ~18K |

**子代理預算縮放：**

| 代理深度 $d$ | 總預算 | WM | Core | Ring |
|-------------|--------|-----|------|------|
| 0（主代理） | 128K | 73K | 30K | 18K |
| 1 | 32K | 18K | 8K | 4K |
| 2 | 8K | 4.5K | 2K | 1K |
| $\geq$ 3 | 4K | 2.2K | 1K | 0.5K |

### 6.2 分層壓縮觸發

當 token 使用率超過閾值時，依優先級觸發壓縮：

| 優先級 | 策略 | 壓縮比 | 品質影響 | 觸發閾值 |
|--------|------|--------|----------|----------|
| 1 | 截斷 ring buffer 中最舊訊息 | 可變 | 低 | 80% |
| 2 | 完整情節 → 摘要 | ~5:1 | 低–中 | 85% |
| 3 | 摘要 → 關鍵事實 | ~3:1 | 中 | 90% |
| 4 | 摺疊低重要性連續區塊 | ~10:1 | 中 | 93% |
| 5 | 丟棄低於重要性閾值的區塊 | 可變 | 中–高 | 95% |

### 6.3 RL 驅動的淘汰策略

輕量線上 RL（REINFORCE with baseline）學習最優記憶淘汰策略：

| 元件 | 規格 |
|------|------|
| **狀態** | 當前 token 使用量 + 可用預算 + 記憶區塊元數據（年齡、重要性、類型、相依數） |
| **動作** | 選擇下一個要淘汰/壓縮的區塊 |
| **獎勵** | 下游任務成功（使用者回饋或 LLM-as-judge）+ token 效率獎勵 |
| **策略網路** | ~500K 參數 MLP, 3 層 |
| **推論延遲** | <5ms |
| **更新頻率** | 每 $K=50$ 回合 |

### 6.4 記憶區塊分頁（Memory Block Paging）

```mermaid
sequenceDiagram
    participant WM as Working Memory
    participant Cache as Page Cache (LRU)
    participant EM as Episodic Memory
    participant KV as KV Cache (Q4)

    WM->>WM: token 使用率達 85%
    WM->>Cache: Page-Out 低優先級區塊
    Cache->>Cache: 保留嵌入向量 + 壓縮摘要

    Note over WM: 後續回合需要被 Page-Out 的區塊

    WM->>Cache: Page-In 請求
    alt KV Cache 命中
        Cache->>KV: 載入 Q4 量化快取
        KV-->>Cache: ~5ms
    else 摘要夠用
        Cache-->>WM: 返回壓縮摘要 (~10ms)
    else 需要完整內容
        Cache->>EM: 從情節記憶重新載入
        EM-->>Cache: ~100ms
        Cache-->>WM: 返回完整內容
    end
```

### 6.5 防爆保證總表

| 保證 | 機制 |
|------|------|
| **硬性 token 上限** | 組裝階段強制檢查，永不超過模型限制 |
| **每回合增長上限** | 每回合最多新增 $K=5$ 個新區塊 |
| **自動壓縮** | 預算壓力超過 80% 時自動觸發分層壓縮 |
| **背景清理** | 閒時鞏固移除冗餘 + TTL 過期清理 |
| **無無界累積** | 情節設有 TTL，語義事實設有過時檢查 |

---

## 7. 主代理與子代理碎形隔離

### 7.1 隔離架構圖

```mermaid
graph TB
    subgraph "Fractal Isolation Boundaries 碎形隔離邊界"
        subgraph "Main Agent Sandbox (depth=0)"
            MA_CTX["Context: 128K tokens"]
            MA_STACK["Memory Stack: WM + EM + SM"]
            MA_FLDR["Folder 摺疊引擎"]
        end

        subgraph "Subagent A Sandbox (depth=1)"
            SA_CTX["Context: 32K tokens"]
            SA_STACK["Memory Stack: WM + EM"]
            SA_FLDR["Folder 摺疊引擎"]
        end

        subgraph "Subagent B Sandbox (depth=2)"
            SB_CTX["Context: 8K tokens"]
            SB_STACK["Memory Stack: WM + EM"]
            SB_FLDR["Folder 摺疊引擎"]
        end
    end

    MA_CTX -->|派發任務| SA_CTX
    SA_CTX -->|派發子任務| SB_CTX

    SB_CTX -->|僅回傳 FoldedResult| SA_CTX
    SA_CTX -->|僅回傳 FoldedResult| MA_CTX

    MA_STACK -.-|完全隔離| SA_STACK
    SA_STACK -.-|完全隔離| SB_STACK
```

### 7.2 子代理生命週期狀態機

```mermaid
stateDiagram-v2
    [*] --> Created: 主代理派發任務
    Created --> Running: 初始化獨立 WM+EM+Folder
    Running --> Running: 執行步驟<br/>(獨立記憶管理)
    Running --> Folding: 任務完成或逾時
    Folding --> Terminated: 回傳 FoldedResult 至父代理
    Terminated --> [*]: 釋放資源

    note right of Running
        子代理擁有獨立的:
        - Working Memory
        - Episodic Memory
        - 摺疊引擎 (MLP+安全網)
        - 信任評分器
        - 檢索引擎 (可選)
    end note

    note right of Folding
        僅以下內容回傳父代理:
        - FoldedResult (摺疊摘要)
        - Key Facts (關鍵事實)
        - Outcome (成功/失敗/部分)
        - Trust Score (信任分數)
        - Token Cost (token 成本)
        禁止回傳:
        - 中間執行步驟完整內容
        - 子代理內部工具調用細節
        - 子代理 WM 完整狀態
        - 未摺疊的原始對話回合
    end note
```

### 7.3 跨邊界資料傳遞規範

**允許傳遞（子代理 → 父代理）：**

```json
{
  "task_id": "sub:task:abc123",
  "status": "completed",
  "folded_result": {
    "summary": "修復了 utils.ts 中 3 個型別錯誤，型別檢查通過",
    "key_facts": [
      {"fact": "錯誤位於 L45, L78, L102", "confidence": 1.0},
      {"fact": "使用 strictNullChecks 修復", "confidence": 0.95}
    ],
    "fold_level": 1,
    "trust_score": 0.88,
    "token_cost": 145
  },
  "outcome": "success"
}
```

**禁止傳遞：**

| 類型 | 原因 |
|------|------|
| ❌ 中間執行步驟完整內容 | 防止 context 爆炸 |
| ❌ 子代理內部工具調用細節 | 封裝性 |
| ❌ 子代理 WM 完整狀態 | 隔離性 |
| ❌ 未摺疊的原始對話回合 | 資訊最小化原則 |
| ❌ 子代理內部 EM 的完整節點 | 僅回傳摺疊後的關鍵事實 |

### 7.4 子代理記憶回收策略

| 時間點 | 動作 |
|--------|------|
| **立即** | 摺疊結果回傳父代理 |
| **1 小時內** | 子代理 EM 完整保留，支援快速追問 |
| **24 小時後** | EM 壓縮為僅保留關鍵事實 |
| **7 天後** | 若未被重新參照，完全清除 |

### 7.5 多層嵌套代理的信任衰減

信任分數隨代理嵌套深度自然衰減：

$$T(d) = T_0 \cdot \exp(-\tau \cdot d)$$

其中 $\tau = 0.2$（深度衰減係數）。

| 深度 $d$ | 信任保留率 | 說明 |
|-----------|-----------|------|
| 0（主代理） | 100% | 直接使用者互動 |
| 1 | 81.9% | 主代理派發的任務 |
| 2 | 67.0% | 子代理再派發的子任務 |
| 3 | 54.9% | 深層嵌套，信任大幅衰減 |

---

## 8. 信任與安全層

### 8.1 雙軌信任評分

FMA 同時使用兩種互補的信任評分機制：

```mermaid
graph LR
    subgraph "Dual-Trust Scoring"
        MEM[記憶事件] --> BAYES[Bayesian Trust<br/>Beta 分佈建模<br/>長期信任趨勢]
        MEM --> KALMAN[Kalman Trust<br/>卡爾曼濾波<br/>平滑即時更新]

        BAYES --> EXPECT["E[trust] = α/(α+β)"]
        KALMAN --> SMOOTH["U_new = U + K·(meas - U)"]

        EXPECT --> FUSION[信任融合<br/>0.7×Bayesian + 0.3×Kalman]
        SMOOTH --> FUSION
    end
```

### 8.2 貝氏信任評分（來源：SuperLocalMemory）

$$P(\text{trust} \mid \text{data}) = \text{Beta}(\alpha, \beta)$$

$$\alpha = \alpha_0 + \text{positive\_evidence}, \quad \beta = \beta_0 + \text{negative\_evidence}$$

$$\mathbb{E}[\text{trust}] = \frac{\alpha}{\alpha + \beta}$$

初始先驗：$\alpha_0 = 2, \beta_0 = 2$（初始信任 = 0.5，中性未知）。

### 8.3 卡爾曼信任更新（來源：MemArchitect）

```python
def update_trust(U, P, measurement, Q=0.05, R_noise=0.1):
    U_pred = U                              # Predict
    P_pred = P + Q
    K = P_pred / (P_pred + R_noise)         # Kalman gain
    U_new = U_pred + K * (measurement - U_pred)
    P_new = (1 - K) * P_pred
    return U_new, P_new
```

初始值：$U = 0.5$, $P = 0.1$。

### 8.4 記憶投毒防禦

**z-score 異常檢測：**

$$\text{z-score}(m) = \frac{\text{trust}(m) - \mu_{\text{agent}}}{\sigma_{\text{agent}}}$$

若 $\text{z-score}(m) < -2.0$，標記為異常並隔離。

**信任分離度（Trust Separation Gap）：**

$$\text{Gap} = \mathbb{E}[\text{trust}_{\text{clean}}] - \mathbb{E}[\text{trust}_{\text{poisoned}}]$$

目標：$\text{Gap} \geq 0.85$（論文實測 Gap = 0.90）。

### 8.5 來源追蹤（Provenance）

每條記憶攜帶完整的來源追蹤鏈：

```json
{
  "provenance": {
    "source_session": "session-42",
    "source_agent_id": "agent:sub:code-review-7",
    "source_agent_depth": 1,
    "creation_context": "code_bug_fix",
    "evidence_messages": ["msg-101", "msg-105"],
    "parent_provenance": null
  }
}
```

### 8.6 跨語言信任調整

$$\text{trust}_{\text{adjusted}} = \text{trust}_{\text{base}} \times \omega_{\text{lang\_src}}(L_{\text{source}}) \times \omega_{\text{trans}}(L_{\text{source}}, L_{\text{query}})$$

- $\omega_{\text{lang\_src}}(L)$：語言來源可靠度（預設 0.95）
- $\omega_{\text{trans}}(L_s, L_q)$：跨語言轉換忠實度（預設 0.90）

---

## 9. 記憶鞏固與背景維護

### 9.1 八階段鞏固流水線

```mermaid
graph TB
    P1["Phase 1: Clustering<br/>嵌入相似度 + 實體重疊<br/>含跨語言聚類"] -->
    P2["Phase 2: Fact Extraction<br/>LLM 提取跨情節重複事實<br/>多語言摘要"] -->
    P2B["Phase 2B: Cross-Lingual Alignment<br/>跨語言事實對齊<br/>同義翻譯合併<br/>cos_sim > θ_align"] -->
    P3["Phase 3: Confidence Calibration<br/>獨立來源增加信心<br/>跨語言矛盾降低信心"] -->
    P4["Phase 4: Semantic Promotion<br/>信心超閾值 → SM<br/>低信心 → 保留於 EM"] -->
    P5["Phase 5: Contradiction Resolution<br/>標記衝突，保留雙方<br/>附來源追蹤與語言標記"] -->
    P6["Phase 6: Graph Optimization<br/>合併等效實體<br/>移除冗餘邊<br/>建立跨語言同義邊"] -->
    P7["Phase 7: Translation Cache Warm<br/>預熱高頻跨語言事實翻譯<br/>更新 SemanticFact.translations"] -->
    P8["Phase 8: Importance Re-scoring<br/>基於下游使用模式<br/>調整 importance_score"]
```

### 9.2 FSRS 記憶衰減與穩定性（來源：MemArchitect）

**可提取性：**

$$R(t) = \left(1 + \frac{19}{9} \cdot \frac{t}{S}\right)^{-1}$$

- $S$：穩定性（天），初始值 2.0
- $t$：經過時間（天）

**穩定性更新（成功檢索後）：**

$$S_{\text{new}} = \min\left(S \cdot \left[1 + 0.5 \cdot (11 - D) \cdot (e^{1.5(1-R)} - 1)\right], 3650\right)$$

- $D$：難度因子 (1~10)，初始 5.0
- 失敗時：$S_{\text{new}} = S \times 0.5$

### 9.3 熵觸發清理（來源：MemArchitect）

```python
def should_consolidate(memory, R, gzip_ratio_threshold=0.4):
    compressed_ratio = len(gzip(memory.content)) / len(memory.content)
    return compressed_ratio < gzip_ratio_threshold and 0.3 <= R < 0.7
```

| 條件 | 動作 |
|------|------|
| $R < 0.3$ | 刪除記憶 |
| $0.3 \leq R < 0.7$ 且壓縮比 < 0.4 | 壓縮為語義事實（LLM 摘要） |
| $R \geq 0.7$ | 保留不變 |

### 9.4 記憶再鞏固更新（來源：Memory Reconsolidation 理論）

記憶在檢索後進入短暫的「不穩定窗口」（預設 4 小時），在此期間可被更新：

```python
class ReconsolidationManager:
    def __init__(self, window_hours=4):
        self.window_hours = window_hours

    def retrieve(self, memory_id, query_context):
        memory = storage.get(memory_id)
        memory.labile_until = now() + timedelta(hours=self.window_hours)
        return memory

    def update_during_window(self, memory_id, new_info):
        memory = storage.get(memory_id)
        if now() > memory.labile_until:
            return create_new_memory(new_info)  # 窗口關閉，建立新記憶
        # 窗口內：整合新舊資訊
        updated = integrate(old=memory.content, new=new_info)
        memory.content = updated
        memory.version += 1
        return memory
```

### 9.5 Agent Skills Lifecycle — 技能生命週期（程序記憶）

> **理論來源：** Wu & Zhang, "Agent Skills from the Perspective of Procedural Memory", TechRxiv 2025  
> **FMA 定位：** 將 agent 從成功經驗中學到的可重複使用技能模式，以程序記憶（Procedural Memory）的形式管理其完整生命週期，與記憶摺疊引擎互補。

#### 9.5.1 設計動機

記憶摺疊（§4）解決了「如何壓縮執行軌跡」，但未解決「壓縮後的技能如何被記住、驗證、調用和改良」。FMA 引入技能生命週期，將摺疊後的關鍵事實進一步抽象為**可重複使用的技能節點**，儲存於語義記憶層（Tier 3 SM）。

#### 9.5.2 四階段框架

```mermaid
stateDiagram-v2
    [*] --> LEARN: 從成功情節中提取技能模式
    LEARN --> APPLY: 技能被任務匹配觸發
    APPLY --> LEARN: 驗證不足，回到學習
    APPLY --> CONSOLIDATE: 通過驗證（≥3次成功,成功率≥65%）
    CONSOLIDATE --> APPLY: 再次匹配到任務
    APPLY --> REFINE: 成功率下降（≥5次調用,成功率≤50%）
    REFINE --> CONSOLIDATE: 改良後重新固化

    note right of LEARN
        階段 1
        從 Episode 提取
        confidence < 0.65
    end note

    note right of CONSOLIDATE
        階段 2
        提升至 SemanticFact
        confidence ≥ 0.65
    end note

    note right of REFINE
        階段 4
        基於回饋改良
        更新描述 + 信心恢復
    end note
```

#### 9.5.3 階段 1：LEARN（學習）

**觸發條件：** 當一個情節（Episode）被摺疊後，產生高重要性（importance > 0.7）的事實時，FMA 自動嘗試提取可重複使用的技能模式。

**提取策略：**

| 策略 | 說明 |
|------|------|
| **模式歸納** | 從多個成功情節中歸納共同的成功模式（如「先讀取檔案→分析語法樹→修復錯誤」） |
| **失敗分析** | 從失敗情節中提取應避免的模式 |
| **工具組合** | 識別常用的工具調用組合，抽象為技能 |

**資料結構（`SkillRecord`）：**

```json
{
  "skill_id": "skill:code_review:a1b2c3d4",
  "name": "code_review",
  "description": "Review code for type errors, null checks, and edge cases",
  "stage": "learn",
  "source_episodes": ["ep:conv:sess42:turn7"],
  "source_agent_id": "agent:main",
  "source_agent_depth": 0,
  "activation_count": 0,
  "success_count": 0,
  "failure_count": 0,
  "learned_at": "2026-06-25T10:30:00Z",
  "prerequisites": ["code_analysis"],
  "tags": ["code", "review", "quality"],
  "confidence": 0.5
}
```

**LEARN 階段的關鍵屬性：**
- `confidence` 初始為 0.5（中性未知）
- 技能尚未經過足夠驗證，不可被 `match_skills()` 匹配
- 與 ConsolidationPipeline Phase 2（事實提取）聯動

#### 9.5.4 階段 2：CONSOLIDATE（鞏固）

**觸發條件：** 技能經過 ≥3 次成功調用且成功率 ≥65% 後，調用 `consolidate()`。

**公式：**

$$S_{\text{ready}} = \begin{cases} \text{true} & \text{if stage} \in \{\text{LEARN}, \text{APPLY}\} \land \text{activations} \geq 3 \land \text{success\_rate} \geq 0.65 \\ \text{false} & \text{otherwise} \end{cases}$$

$$\text{success\_rate} = \frac{\text{success\_count}}{\text{success\_count} + \text{failure\_count}}$$

**CONSOLIDATE 階段動作：**

| 步驟 | 動作 |
|------|------|
| 1 | `stage` → `CONSOLIDATE` |
| 2 | `consolidated_at` 設為當前時間戳 |
| 3 | `confidence` 更新為 `success_rate` |
| 4 | 技能寫入 `SemanticFact`（Tier 3 SM），與 `ConsolidationPipeline` Phase 4 聯動 |
| 5 | 技能現在可被 `match_skills()` 匹配 |

**與記憶鞏固流水線的關係：**

```
ConsolidationPipeline Phase 4 (Promotion)
    │
    ├── 一般事實：confidence ≥ 0.65 → SM
    └── 技能模式：SkillsLifecycle.consolidate() → SM
```

#### 9.5.5 階段 3：APPLY（應用）

**觸發條件：** 當 agent 收到新任務時，`match_skills()` 從已鞏固的技能中匹配最相關的技能。

**匹配算法（基於 Jaccard 相似度 + 成功率加權）：**

$$\text{match\_score}(s, q) = \text{Jaccard}(\text{desc}_s, q) \times (0.5 + 0.5 \cdot \text{success\_rate}_s) \times \text{confidence}_s$$

$$\text{Jaccard}(A, B) = \frac{|A \cap B|}{|A \cup B|}$$

其中 $\text{desc}_s$ 是技能描述的分詞集合，$q$ 是任務描述的分詞集合。

**APPLY 階段動作：**

| 步驟 | 動作 |
|------|------|
| 1 | 匹配到的技能 `stage` → `APPLY` |
| 2 | `activation_count += 1` |
| 3 | `last_activated_at` 更新 |
| 4 | 技能描述注入 agent context（透過 `SkillRuntimeMiddleware`） |

#### 9.5.6 階段 4：REFINE（改良）

**觸發條件：** 已鞏固的技能在後續應用中成功率下降。

**觸發公式：**

$$S_{\text{needs\_refine}} = \begin{cases} \text{true} & \text{if stage} \in \{\text{CONSOLIDATE}, \text{APPLY}\} \land \text{activations} \geq 5 \land \text{success\_rate} \leq 0.5 \\ \text{false} & \text{otherwise} \end{cases}$$

**REFINE 階段動作：**

| 步驟 | 動作 |
|------|------|
| 1 | `stage` → `REFINE` |
| 2 | `refined_at` 設為當前時間戳 |
| 3 | `confidence` 衰減 0.1（最低 0.1） |
| 4 | 觸發 LLM 分析失敗原因，生成改良描述 |

**改良後（調用 `refine()`）：**

| 步驟 | 動作 |
|------|------|
| 1 | `stage` → `CONSOLIDATE` |
| 2 | `confidence += 0.15`（上限 0.95） |
| 3 | `description` 更新為改良版本 |
| 4 | 更新對應的 `SemanticFact` |

#### 9.5.7 技能生命週期參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| `promotion_threshold` | 3 | 2–10 | LEARN→CONSOLIDATE 的最低調用次數 |
| `success_threshold` | 0.65 | 0.5–0.9 | CONSOLIDATE 的最低成功率 |
| `degradation_threshold` | 0.5 | 0.3–0.7 | REFINE 觸發的最高成功率 |
| `refine_confidence_boost` | 0.15 | 0.05–0.3 | 改良後的信心恢復量 |
| `max_skills_per_match` | 5 | 1–20 | 每次匹配返回的最多技能數 |

#### 9.5.8 與其他 FMA 模組的關係

```mermaid
graph TB
    subgraph "Skills Lifecycle 聯動圖"
        EP["Episode<br/>Tier 2 EM"] -->|事實提取| LEARN["LEARN 階段<br/>SkillsLifecycle.learn"]
        LEARN -->|通過驗證| CONSOLIDATE["CONSOLIDATE 階段<br/>SkillsLifecycle.consolidate"]
        CONSOLIDATE -->|寫入| SM["SemanticFact<br/>Tier 3 SM"]
        SM -->|匹配| APPLY["APPLY 階段<br/>SkillsLifecycle.match_skills"]
        APPLY -->|回饋| FB["RetrievalFeedbackTracker"]
        FB -->|成功率下降| REFINE["REFINE 階段<br/>SkillsLifecycle.refine"]
        REFINE -->|改良後重新固化| CONSOLIDATE

        CP["ConsolidationPipeline<br/>Phase 4 Promotion"] -.->|聯動| CONSOLIDATE
        FLD["MemoryFolder<br/>折疊引擎"] -.->|提供高重要性事實| LEARN
    end
```

---

## 10. 多語言記憶架構

### 10.1 語言原生設計總覽

FMA 的多語言支援**原生內建**於每個記憶層級，非附加模組：

```mermaid
graph TB
    subgraph "Language-Native Memory Lifecycle"
        subgraph "Ingestion"
            INPUT[多語言輸入] --> DETECT[Language Detector<br/>ISO 639-3<br/>100+ 語言]
            DETECT --> EMBED[Multilingual Embedding<br/>BGE-M3 1024d<br/>統一向量空間]
            EMBED --> TAG[Language Tagging<br/>寫入 MemoryBlock.language]
        end

        subgraph "Storage"
            TAG --> WM_LANG[WM: language 欄位]
            TAG --> EM_LANG[EM: 原始語言 + cross_lingual_links]
            TAG --> SM_LANG["SM: 主要語言 + translations[] 陣列"]
        end

        subgraph "Retrieval"
            Q["查詢 q (語言 Lq)"] --> Q_EMBED[嵌入 q]
            Q_EMBED --> SAME_LANG[搜尋 Lq 分片<br/>同語言精確匹配]
            Q_EMBED --> CROSS_LANG[搜尋跨語言質心<br/>cos_sim > θ_cross]
            SAME_LANG --> MERGE[RRF 合併]
            CROSS_LANG --> MERGE
        end

        subgraph "Merging"
            F_EN["en: 'Alice likes video'"]
            F_ZH["zh-Hant: 'Alice 喜歡影片'"]
            F_JA["ja: 'Aliceは動画が好き'"]
            F_EN -->|cos_sim > 0.92| ALIGNED[Cross-Lingual Alignment]
            F_ZH -->|cos_sim > 0.92| ALIGNED
            F_JA -->|cos_sim > 0.92| ALIGNED
            ALIGNED --> MERGED_FACT["合併為單一 SemanticFact<br/>language: en (主要)<br/>translations: [zh-Hant, ja]"]
        end
    end
```

### 10.2 語言偵測與分詞策略

| 語言代碼 | 語言 | 分詞策略 | 混合語言支援 |
|----------|------|----------|------------|
| `en` | 英文 | `\w+` word-boundary | ✅ per-segment script-aware |
| `zh-Hans` | 簡體中文 | jieba 混合分詞 | ✅ |
| `zh-Hant` | 繁體中文 | jieba + dict.txt.big（~580K 繁體詞條）→ 字元級 fallback | ✅ |
| `ja` | 日文 | fugashi + UniDic | ✅ |
| `ko` | 韓文 | kiwipiepy | ✅ |
| `fr`, `de`, `es`, ... | 歐洲語言 | `\w+` word-boundary | ✅ |
| `ar`, `he` | 右至左語言 | farasa + 字元級 | ✅ |
| 混合語言 | 多語言混合 | `_split_by_script()` 逐段分詞後合併 | ✅ |

### 10.3 多語言嵌入策略（BGE-M3 Matryoshka）

使用 BGE-M3 多語言嵌入模型，支援 Matryoshka 分維儲存：

| 層級 | 維度 | 用途 | 儲存量（每向量） |
|------|------|------|-----------------|
| SM（長期） | 1024d | 最高精度語義儲存 | ~4 KB |
| EM（中期） | 512d | 平衡精度與效能 | ~2 KB |
| WM（即時） | 256d | 快速即時匹配 | ~1 KB |

**Matryoshka 表徵學習：**

$$\text{embed}_{\text{matryoshka}}(x) = [h_1, h_2, \ldots, h_{1024}]$$

支援在同一嵌入中取前 $d \in \{256, 512, 1024\}$ 維使用，無需重新編碼。

### 10.4 跨語言 HNSW 索引架構

```mermaid
graph TB
    subgraph "Per-Language HNSW Shards"
        SHARD_EN[(en Shard<br/>HNSW M=16)]
        SHARD_ZH[(zh Shard<br/>HNSW M=16)]
        SHARD_JA[(ja Shard<br/>HNSW M=16)]
        SHARD_OTHER[(other Shard<br/>HNSW M=16)]
    end

    subgraph "Cross-Lingual Centroid Index"
        CENTROID[(Cross-Lingual Centroid<br/>每種語言的語義質心<br/>用於跨語言路由)]
    end

    QUERY[查詢向量 v_q] --> DETECT_LANG{偵測 Lq}
    DETECT_LANG -->|Lq=en| SHARD_EN
    DETECT_LANG -->|Lq=zh| SHARD_ZH
    DETECT_LANG -->|Lq=ja| SHARD_JA

    QUERY --> CENTROID
    CENTROID -->|cos > θ_cross| SHARD_EN
    CENTROID -->|cos > θ_cross| SHARD_ZH
    CENTROID -->|cos > θ_cross| SHARD_JA
    CENTROID -->|cos > θ_cross| SHARD_OTHER
```

**跨語言路由邏輯：**

1. 查詢優先搜尋同語言分片（精確匹配）
2. 同時計算查詢向量與各語言質心的相似度
3. 對 $\cos(v_q, \text{centroid}_L) > \theta_{\text{cross}}$ 的語言分片進行跨語言搜尋
4. 預設 $\theta_{\text{cross}} = 0.75$

### 10.5 跨語言事實合併演算法

```python
def merge_cross_lingual_facts(facts: List[SemanticFact]) -> SemanticFact:
    """合併跨語言相同事實，消除多語言冗餘"""
    # 1. 以最多證據的語言版本為主要版本
    primary = max(facts, key=lambda f: len(f.evidence_chain))

    # 2. 收集所有語言的表述作為翻譯
    translations = []
    for f in facts:
        if f.language != primary.language:
            translations.append({
                "language": f.language,
                "object": f.object,
                "confidence": f.confidence
            })

    # 3. 合併證據鏈（去重）
    merged_evidence = list(set(
        ep for f in facts for ep in f.evidence_chain
    ))

    # 4. 多語言獨立來源 → 更高信心乘積
    merged_confidence = min(
        1 - np.prod([1 - f.confidence for f in facts]),
        0.99
    )

    return SemanticFact(
        fact_id=primary.fact_id,
        language=primary.language,
        translations=translations,
        evidence_chain=merged_evidence,
        confidence=merged_confidence,
        version=max(f.version for f in facts) + 1
    )
```

### 10.6 語言偏好學習

系統透過使用者互動在線學習語言偏好：

$$P(L_{\text{pref}} \mid \text{user}) = \frac{\text{count}(\text{user\_msg}_{\text{lang}=L}) + \alpha_{\text{prior}}}{\sum_{L'} (\text{count}(\text{user\_msg}_{\text{lang}=L'}) + \alpha_{\text{prior}})}$$

- 預設 $\alpha_{\text{prior}} = 1$（Laplace 平滑）
- 當 $P(L_{\text{pref}}) > 0.7$ 時，檢索結果優先返回該語言的記憶版本

---

## 11. 完整流程步驟

### 11.1 主代理對話回合完整流程

```mermaid
sequenceDiagram
    participant User as 使用者
    participant Lang as 語言層
    participant WM as 主代理 WM
    participant RET as 檢索引擎
    participant EM as 主代理 EM
    participant SM as 主代理 SM
    participant FLD as 摺疊引擎
    participant SUB as 子代理

    User->>Lang: 輸入訊息
    Lang->>Lang: 語言偵測 + 多語言嵌入
    Lang->>WM: 標記語言的 MemoryBlock

    Note over WM: === Phase 1: Context Assembly ===
    WM->>RET: memory_search(query, lang=Lq)
    RET->>EM: 五策略平行檢索
    RET->>SM: 圖查詢 + 向量驗證
    RET-->>WM: RRF 融合 + 重排序結果

    Note over WM: === Phase 2: 子代理決策 ===
    alt 需要子代理協助
        WM->>SUB: 派發任務 (僅任務描述)
        SUB->>SUB: 獨立 WM+EM+FLD 執行
        SUB->>FLD: 摺疊執行軌跡
        FLD-->>SUB: FoldedResult
        SUB-->>WM: 僅回傳摺疊結果 (145 tokens)
    end

    Note over WM: === Phase 3: 回應生成 ===
    WM->>WM: 組裝 final context
    WM->>User: 生成回應

    Note over WM: === Phase 4: 記憶儲存 (非同步) ===
    WM->>EM: 儲存本回合 Episode
    WM->>FLD: MLP 重要性評分
    FLD->>EM: 摺疊/保留/摘要決策執行

    Note over EM: === Phase 5: 背景鞏固 (非同步) ===
    EM->>SM: 跨情節事實提取 + 跨語言對齊
    EM->>EM: FSRS 衰減更新 + 熵觸發清理
```

### 11.2 記憶生命週期全貌

```mermaid
flowchart LR
    subgraph "Memory Lifecycle"
        NEW[新經驗輸入] --> ENCODE[編碼 + 語言標記]
        ENCODE --> WM_TIER[WM: 工作記憶<br/>In-Context]
        WM_TIER --> SCORE{MLP 重要性評分}
        SCORE -->|高分 >0.7| EM_STORE[EM: 完整保留]
        SCORE -->|中分 0.3-0.7| EM_SUMM[EM: 摘要儲存]
        SCORE -->|低分 <0.3| DISCARD[丟棄]

        EM_STORE --> DECAY[時間衰減]
        EM_SUMM --> DECAY
        DECAY --> FSRS{FSRS 可提取性}
        FSRS -->|R < 0.3| DELETE[刪除]
        FSRS -->|0.3 ≤ R < 0.7| COMPRESS[熵觸發壓縮]
        FSRS -->|R ≥ 0.7| KEEP[保留]

        COMPRESS --> PROMOTE{跨情節信心 ≥ 0.65?}
        PROMOTE -->|是| SM_TIER[SM: 語義記憶<br/>永久儲存 + 多語言翻譯]
        PROMOTE -->|否| EM_KEEP[保留於 EM]

        SM_TIER --> STALE{過時檢查}
        STALE -->|過時| REVERIFY[觸發重新驗證]
        STALE -->|有效| SM_KEEP[保留]
    end
```

---

## 12. 核心資料結構

### 12.1 Python 類型定義

```python
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from typing import List, Dict, Optional, Any, Callable
from enum import Enum
import uuid
import math
import numpy as np

class MemoryTier(Enum):
    WORKING = "working"
    EPISODIC = "episodic"
    SEMANTIC = "semantic"

class MemoryType(Enum):
    OBSERVATION = "observation"
    REFLECTION = "reflection"
    TOOL_OUTPUT = "tool_output"
    CONVERSATION_TURN = "conversation_turn"
    FOLDED_SUBAGENT = "folded_subagent"
    PLAN = "plan"

class FoldDecision(Enum):
    PRESERVE = "preserve"
    SUMMARIZE = "summarize"
    FOLD = "fold"

class OutcomeStatus(Enum):
    SUCCESS = "success"
    PARTIAL = "partial"
    FAILURE = "failure"

# --- 22-dim Feature Vector ---
@dataclass
class MessageFeatures:
    # Semantic (5)
    msg_length: int
    token_count: int
    tfidf_rarity: float
    semantic_density: float
    query_cosine_sim: float
    # Structural (6)
    role_type: int              # 0=user, 1=assistant, 2=system, 3=tool
    position_in_session: float
    has_code_block: int         # 0/1
    tool_call_count: int
    file_path_count: int
    url_count: int
    # Temporal (5)
    absolute_timestamp: float
    time_from_session_start: float
    delta_from_prev_msg: float
    estimated_session_length: float
    remaining_turns: int
    # Interaction (6)
    was_referenced_before: int
    reference_count: int
    sentiment_polarity: float
    contains_question: int
    contains_instruction_kw: int
    error_indicator: int

# --- Core Memory Structures ---
@dataclass
class MemoryBlock:
    """Tier 1: Working Memory Block"""
    block_id: str               # "wm:type:uuid"
    type: MemoryType
    content: str
    language: str               # ISO 639-3, e.g. "en", "zh-Hant"
    token_count: int
    priority: float             # [0, 1]
    created_at: datetime
    expires_after_turns: int
    dependencies: List[str]
    source_agent_depth: int
    trust_score: float

@dataclass
class Provenance:
    source_session: str
    source_agent_id: str
    source_agent_depth: int
    creation_context: str
    evidence_messages: List[str]
    parent_provenance: Optional['Provenance'] = None

@dataclass
class Episode:
    """Tier 2: Episodic Memory Node"""
    episode_id: str
    session_id: str
    agent_id: str
    agent_depth: int
    language: str               # ISO 639-3
    timestamp: datetime
    decay_lambda: float         # 時間衰減常數
    type: MemoryType
    summary: str
    full_text: Optional[str]
    key_entities: List[str]
    key_facts: List[Dict[str, Any]]
    outcome: OutcomeStatus
    importance_score: float
    fold_level: int             # 0 = 原始, 1+ = 摺疊層級
    parent_episode_id: Optional[str]
    cross_lingual_links: List[str]
    provenance: Provenance
    embedding: Optional[List[float]]
    graph_links: List[Dict[str, str]]
    trust_score: float
    positive_evidence: float
    negative_evidence: float
    created_at: datetime
    last_accessed: datetime
    access_count: int
    labile_until: Optional[datetime] = None  # 再鞏固窗口

@dataclass
class SemanticFact:
    """Tier 3: Semantic Memory Node"""
    fact_id: str
    subject: str
    predicate: str
    object: str
    language: str               # 主要語言
    confidence: float
    evidence_chain: List[str]   # episode_ids
    contradicted_by: List[str]
    translations: List[Dict[str, Any]]
    version: int
    created_at: datetime
    last_verified_at: datetime
    staleness_threshold_days: int
    source_agent_depth: int
    provenance: Provenance
    embedding: Optional[List[float]]

@dataclass
class FoldedResult:
    """摺疊後的子代理回傳結果"""
    task_id: str
    status: OutcomeStatus
    summary: str
    key_facts: List[Dict[str, Any]]
    fold_level: int
    trust_score: float
    token_cost: int
    original_step_count: int

@dataclass
class AgentMemoryStack:
    """單一代理的完整記憶堆疊"""
    agent_id: str
    agent_depth: int
    working_memory: List[MemoryBlock]
    episodic_store: Any         # Vector + Graph store interface
    semantic_store: Any         # Graph + Relational store interface
    folder: 'MemoryFolder'
    trust_manager: 'TrustManager'
    token_budget: int

    def get_total_budget(self) -> int:
        return max(4096, int(131072 / (4 ** self.agent_depth)))
```

### 12.2 記憶摺疊引擎

```python
@dataclass
class MemoryFolder:
    """記憶摺疊引擎"""
    mlp_model: Any              # 20K param MLP
    feature_extractor: Callable
    safeguards: List['FoldRule']
    theta_high: float = 0.7
    theta_low: float = 0.3
    kappa_fold_decay: float = 0.15

    def score_importance(self, episode: Episode) -> float:
        features = self.feature_extractor(episode)
        return self.mlp_model(features)

    def decide_fold_action(self, episode: Episode) -> FoldDecision:
        for rule in self.safeguards:
            if rule.matches(episode):
                return FoldDecision.PRESERVE
        score = self.score_importance(episode)
        if score > self.theta_high:
            return FoldDecision.PRESERVE
        elif score > self.theta_low:
            return FoldDecision.SUMMARIZE
        else:
            return FoldDecision.FOLD

    def fold_episodes(self, episodes: List[Episode]) -> FoldedResult:
        decisions = [self.decide_fold_action(ep) for ep in episodes]
        preserved = [ep for ep, d in zip(episodes, decisions)
                     if d == FoldDecision.PRESERVE]
        summarized = [self._summarize(ep) for ep, d in zip(episodes, decisions)
                      if d == FoldDecision.SUMMARIZE]
        folded = [ep.key_facts for ep, d in zip(episodes, decisions)
                  if d == FoldDecision.FOLD]
        return self._build_folded_result(preserved, summarized, folded)

    def _summarize(self, episode: Episode) -> str:
        """使用輕量 LLM 生成單句摘要"""
        pass

    def _build_folded_result(self, preserved, summarized, folded) -> FoldedResult:
        """組合摺疊結果"""
        pass

@dataclass
class FoldRule:
    """摺疊安全網規則"""
    rule_id: str
    description: str
    def matches(self, episode: Episode) -> bool:
        pass
```

### 12.3 信任管理器

```python
@dataclass
class TrustManager:
    """貝氏 + 卡爾曼雙軌信任管理"""
    alpha_prior: float = 2.0
    beta_prior: float = 2.0
    kalman_Q: float = 0.05
    kalman_R: float = 0.1
    poison_z_threshold: float = -2.0
    tau_depth_decay: float = 0.2

    def compute_bayesian_trust(self, memory: Episode) -> float:
        alpha = self.alpha_prior + memory.positive_evidence
        beta = self.beta_prior + memory.negative_evidence
        return alpha / (alpha + beta)

    def update_kalman(self, U: float, P: float,
                      measurement: float) -> tuple[float, float]:
        U_pred = U
        P_pred = P + self.kalman_Q
        K = P_pred / (P_pred + self.kalman_R)
        U_new = U_pred + K * (measurement - U_pred)
        P_new = (1 - K) * P_pred
        return U_new, P_new

    def depth_decay(self, trust: float, depth: int) -> float:
        return trust * math.exp(-self.tau_depth_decay * depth)

    def detect_poisoning(self, memories: List[Episode]) -> List[Episode]:
        scores = [m.trust_score for m in memories]
        mu = np.mean(scores)
        sigma = np.std(scores)
        return [m for m in memories
                if (m.trust_score - mu) / sigma < self.poison_z_threshold]
```

---

## 13. 數學公式彙整

### 13.1 記憶重要性評分

**MLP 前向傳播：**

$$f_\theta(x) = W_3 \cdot \text{ReLU}(W_2 \cdot \text{ReLU}(W_1 \cdot x + b_1) + b_2) + b_3$$

**損失函數：**

$$\mathcal{L} = -\frac{1}{N} \sum_{i=1}^{N} \left[ y_i \log \hat{y}_i + (1-y_i) \log(1-\hat{y}_i) \right]$$

### 13.2 檢索加權分數

**綜合檢索分數（Generative Agents 公式）：**

$$S(m, q) = \alpha \cdot \text{recency}(m) + \beta \cdot \text{relevance}(m, q) + \gamma \cdot \text{importance}(m)$$

**時間新近度：**

$$\text{recency}(m) = \begin{cases} 1.0 & \text{if BM25}_{\text{raw}}(m, q) > 2.0 \\ \exp(-\lambda \cdot \Delta t_{\text{days}}) & \text{otherwise} \end{cases}$$

**語義相關性：**

$$\text{relevance}(m, q) = \cos(\text{embed}(m), \text{embed}(q))$$

### 13.3 RRF 融合

$$S_{\text{RRF}}(d) = \sum_{m \in \{\text{vec}, \text{graph}, \text{temp}, \text{kwd}, \text{xling}\}} \frac{1}{60 + \text{rank}_m(d)}$$

### 13.4 最終排序分數

$$\text{final\_score}(m) = S_{\text{RRF}}(m) \times \text{importance}(m)^{1.0} \times \text{recency}(m)^{0.5} \times \text{trust}(m)^{0.8} \times \text{novelty\_bonus}^{0.2} \times \text{lang\_match}(m, q)^{0.6}$$

### 13.5 PPR 圖遍歷

**種子權重：**

$$w_{\text{seed}}(n) = \sin^2(n, q)$$

**迭代更新（$\alpha = 0.6$）：**

$$r_j^{(t+1)} = (1-\alpha) v_j + \alpha \sum_i r_i^{(t)} P_{ij} + \alpha S^{(t)} v_j$$

**最終圖得分：**

$$\text{score}_{\text{graph}}(n) = 0.1 \cdot \text{ppr}(n) + 1.0 \cdot \text{sim}(n, q)$$

### 13.6 BM25 關鍵詞匹配

$$\text{BM25}(D, Q) = \sum_{i=1}^{n} \text{IDF}(q_i) \cdot \frac{f(q_i, D) \cdot (k_1 + 1)}{f(q_i, D) + k_1 \cdot (1 - b + b \cdot \frac{|D|}{\text{avgdl}})}$$

其中 $k_1 = 1.5$, $b = 0.75$。

### 13.7 記憶衰減（FSRS）

**可提取性：**

$$R(t) = \left(1 + \frac{19}{9} \cdot \frac{t}{S}\right)^{-1}$$

**穩定性增長（成功檢索後）：**

$$S_{\text{new}} = \min\left(S \cdot \left[1 + 0.5 \cdot (11 - D) \cdot (e^{1.5(1-R)} - 1)\right], 3650\right)$$

### 13.8 信任分數

**貝氏期望：**

$$\mathbb{E}[\text{trust}] = \frac{\alpha_0 + \text{pos}}{\alpha_0 + \beta_0 + \text{pos} + \text{neg}}$$

**卡爾曼增益：**

$$K = \frac{P + Q}{P + Q + R_{\text{noise}}}$$

**卡爾曼更新：**

$$U_{\text{new}} = U + K \cdot (\text{measurement} - U)$$

### 13.9 深度衰減

**Token 預算：**

$$B(d) = \max\left(4096, \frac{131072}{4^d}\right)$$

**信任衰減：**

$$T(d) = T_0 \cdot e^{-0.2 \cdot d}$$

**摺疊層級信任衰減：**

$$\text{trust}_{\text{folded}} = \text{trust}_{\text{original}} \cdot e^{-0.15 \cdot \text{fold\_level}}$$

### 13.10 樞紐抑制

$$w_{\text{dampened}} = w_{\text{base}} \cdot \min\left(1.0, \frac{50}{\text{degree}}\right)$$

### 13.11 組合嵌入（注意力池化，無參數）

$$h_{\text{composed}} = h_{\text{content}} + \sum_i \alpha_i \cdot h_{\text{child},i}$$

$$\alpha_i = \text{softmax}\left(\frac{h_{\text{content}} \cdot h_{\text{child},i}}{\sqrt{d}}\right)$$

### 13.12 跨語言公式集

**跨語言相似度：**

$$\text{sim}_{\text{xling}}(m, q) = \begin{cases} \cos(\text{embed}(m), \text{embed}(q)) & \text{if } L_m = L_q \\ \cos(\text{embed}(m), \text{embed}(q)) \cdot \omega_{\text{align}}(L_m, L_q) & \text{if } L_m \neq L_q \end{cases}$$

**語言對齊權重：**

$$\omega_{\text{align}}(L_a, L_b) = \min\left(1.0, \frac{\text{align\_score}(L_a, L_b)}{0.85}\right)$$

**語言匹配加權：**

$$\text{lang\_match}(m, q) = \begin{cases} 1.0 & \text{if } L_m = L_q \\ 0.85 & \text{if 存在跨語言翻譯對齊} \\ 0.425 & \text{otherwise} \end{cases}$$

**跨語言信心合併（多語言獨立來源）：**

$$\text{confidence}_{\text{merged}} = \min\left(1 - \prod_{i=1}^{n} (1 - \text{confidence}_i), 0.99\right)$$

**語言偏好學習（Dirichlet-Multinomial）：**

$$P(L_{\text{pref}} \mid \text{user}) = \frac{\text{count}(\text{user\_msg}_{\text{lang}=L}) + 1}{\sum_{L'} (\text{count}(\text{user\_msg}_{\text{lang}=L'}) + 1)}$$

**跨語言信任調整：**

$$\text{trust}_{\text{adjusted}} = \text{trust}_{\text{base}} \times 0.95 \times 0.90$$

---

## 14. 參數配置總表

### 14.1 記憶摺疊參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| $\theta_{\text{high}}$ | 0.7 | 0.6–0.9 | PRESERVE 閾值 |
| $\theta_{\text{low}}$ | 0.3 | 0.1–0.5 | SUMMARIZE 閾值 |
| $\kappa$ (摺疊層級衰減) | 0.15 | 0.05–0.3 | 信任衰減係數 |
| MLP 隱藏層 | [128, 128] | [64–256] | 神經元配置 |
| MLP 學習率 | 0.001 | 1e-4–1e-2 | Adam optimizer |
| MLP batch_size | 32 | 16–128 | 訓練批次 |
| MLP epochs | 50 | 20–200 | 訓練輪數 |
| 安全網規則數 | 6 | 3–10 | 強制保留規則 |

### 14.2 檢索參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| $\alpha$ (新近度權重) | 1.0 | 0–5 | 檢索加權 |
| $\beta$ (相關性權重) | 1.0 | 0–5 | 檢索加權 |
| $\gamma$ (重要性權重) | 1.0 | 0–5 | 檢索加權 |
| $\lambda$ (日衰減) | 0.05 | 0.01–0.2 | 時間衰減常數 |
| $k_{\text{RRF}}$ | 60 | 30–100 | RRF 融合常數 |
| $k_T$ (主題) | 10 | 5–20 | 粗到細檢索 |
| $k_E$ (情節) | 10 | 5–20 | 粗到細檢索 |
| $k_F$ (事實) | 30 | 10–50 | 粗到細檢索 |
| PPR $\alpha$ | 0.6 | 0.3–0.9 | 阻尼因子 |
| PPR max_iter | 200 | 50–500 | 最大迭代次數 |
| HNSW $M$ | 16 | 8–64 | 圖連接數 |
| HNSW ef_construction | 200 | 100–500 | 建構搜尋寬度 |
| HNSW ef_search | 64 | 16–256 | 查詢搜尋寬度 |
| $\epsilon$ (語言權重) | 0.6 | 0.2–1.0 | 最終得分語言匹配指數 |
| $\lambda_{\text{lang}}$ | 0.85 | 0.7–1.0 | 跨語言匹配折扣係數 |
| $\theta_{\text{align}}$ | 0.85 | 0.7–0.95 | 跨語言對齊品質閾值 |
| $\theta_{\text{cross}}$ | 0.75 | 0.6–0.9 | 跨語言路由相似度閾值 |

### 14.3 Context 預算參數

| 參數 | d=0 (主代理) | d=1 | d=2 | d≥3 |
|------|-------------|-----|-----|-----|
| 總 token 預算 | 128K | 32K | 8K | 4K |
| WM 比例 | 60% | 56% | 56% | 55% |
| Core 比例 | 25% | 25% | 25% | 25% |
| Ring 比例 | 15% | 19% | 19% | 20% |
| 壓縮觸發 1 | 80% | 75% | 70% | 65% |
| 壓縮觸發 2 | 85% | 82% | 78% | 75% |
| 壓縮觸發 3 | 90% | 88% | 85% | 82% |
| 壓縮觸發 4 | 93% | 92% | 90% | 88% |
| 壓縮觸發 5 | 95% | 95% | 95% | 95% |

### 14.4 信任參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| $\alpha_0$ (Beta prior) | 2.0 | 0.5–5.0 | 正面證據先驗 |
| $\beta_0$ (Beta prior) | 2.0 | 0.5–5.0 | 負面證據先驗 |
| Kalman $Q$ | 0.05 | 0.01–0.2 | 過程噪聲 |
| Kalman $R$ | 0.1 | 0.05–0.5 | 觀測噪聲 |
| $\tau$ (深度衰減) | 0.2 | 0.1–0.5 | 嵌套深度信任衰減 |
| Poison z-score | -2.0 | -3.0 – -1.5 | 投毒檢測靈敏度 |

### 14.5 FSRS 衰減參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| $S_0$ (初始穩定性) | 2.0 天 | 1–7 | 初始穩定性 |
| $D_0$ (初始難度) | 5.0 | 1–10 | 初始難度 |
| request_retention | 0.9 | 0.7–0.95 | 目標可提取性 |
| gzip_ratio_threshold | 0.4 | 0.2–0.6 | 熵觸發清理閾值 |
| 檢查間隔 | 1 小時 | 30min–6hr | 背景清理頻率 |

### 14.6 再鞏固參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| reconsolidation_window | 4 小時 | 1–12 | 不穩定窗口時長 |
| strength_decay | 0.8× | 0.5–0.95 | 再鞏固後暫時強度衰減 |

### 14.7 多語言參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| $\theta_{\text{align}}$ | 0.85 | 0.7–0.95 | 跨語言對齊品質閾值 |
| $\theta_{\text{cross}}$ | 0.75 | 0.6–0.9 | 跨語言路由相似度閾值 |
| $\lambda_{\text{lang}}$ | 0.85 | 0.7–1.0 | 跨語言匹配折扣係數 |
| $\epsilon$ (語言權重) | 0.6 | 0.2–1.0 | 最終得分語言匹配指數 |
| $\omega_{\text{lang\_src}}$ | 0.95 | 0.8–1.0 | 語言來源可靠度 |
| $\omega_{\text{trans}}$ | 0.90 | 0.7–1.0 | 跨語言轉換忠實度 |
| $\alpha_{\text{prior}}$ (語言偏好) | 1.0 | 0.5–5.0 | Laplace 平滑先驗 |
| 嵌入維度 (SM) | 1024d | 256–1024 | BGE-M3 最高精度 |
| 嵌入維度 (EM) | 512d | 256–1024 | 中等精度儲存 |
| 嵌入維度 (WM) | 256d | 128–512 | 快速即時匹配 |
| 語言分片數 | 4 | 2–10 | per-language HNSW shard |
| 翻譯快取 TTL | 24 小時 | 1–168 | 翻譯快取過期時間 |

### 14.8 子代理生命週期參數

| 參數 | 預設值 | 範圍 | 說明 |
|------|--------|------|------|
| 最大嵌套深度 $d_{\max}$ | 3 | 1–5 | 超過時拒絕建立更深子代理 |
| 同時子代理上限 | 10 | 1–50 | 超過時 FIFO 排隊 |
| 子代理逾時 | 300 秒 | 60–600 | 逾時回傳 Partial Outcome |
| EM 保留（短期） | 1 小時 | 30min–6hr | 支援快速追問 |
| EM 壓縮（中期） | 24 小時 | 6–72hr | 僅保留關鍵事實 |
| EM 清除（長期） | 7 天 | 1–30 天 | 未參照則完全清除 |

---

## 15. 邊界條件與異常處理

### 15.1 邊界條件

| 條件 | 處理策略 |
|------|----------|
| **空記憶庫** | 回退至僅基於當前查詢的無記憶推理；不報錯 |
| **token 預算耗盡** | 觸發最優先級壓縮策略；若仍不足，截斷至硬上限 |
| **子代理逾時** | 回傳 Partial Outcome + 已完成步驟的摺疊結果 + `timeout` 標記 |
| **最大嵌套深度** | $d_{\max} = 3$；超過時拒絕建立更深子代理，改由當前代理自行處理 |
| **嵌入模型不可用** | 降級為純 BM25 + FTS5 關鍵詞檢索 |
| **圖資料庫連接失敗** | 跳過圖遍歷策略，僅使用向量 + 關鍵詞 + 時間掃描 |
| **信任分數極端值** | 裁剪至 $[0.01, 0.99]$，避免 Beta 分佈退化 |
| **最大記憶節點數** | EM 軟上限 100 萬節點；SM 無上限（磁碟限制） |
| **同時子代理數** | 上限 10；超過時排隊，FIFO |
| **單一摺疊節點最大 token** | 500 tokens；超過時遞歸摺疊 |
| **不支援的語言** | lingua-py 回傳 `und`（未確定）；使用通用多語言嵌入 + 字元級 n-gram 分詞 |
| **混合語言輸入** | `LanguageDetector.detect_mixed()` 逐句偵測語言 → 標記多語言分布 → 檢索時依語言比例加權匹配 | ✅ 已實作 |
| **跨語言嵌入品質不足** | 對 $\omega_{\text{align}} < 0.7$ 的語言對禁用跨語言路由，僅使用同語言搜尋 |

### 15.2 異常處理

| 異常 | 偵測方式 | 處理 |
|------|----------|------|
| **記憶洩漏** | 監控 EM 節點數單調增長 | 強制觸發 TTL 清理 + 低分丟棄 |
| **檢索品質下降** | NDCG@5 連續下降 >20% | 觸發檢索權重重新校準（PPO） |
| **信任投毒攻擊** | z-score < -2.0 | 隔離異常記憶 + 降低來源代理信任 |
| **摺疊過度** | fold_level > 3 且重要性仍高 | 標記該路徑為不可摺疊 |
| **Context 碎片化** | 大量小區塊（<20 tokens） | 合併連續小區塊 |
| **事實矛盾** | 同一 predicate 多個 object 且 valid_to=infinity | 標記 contradicts 邊，查詢時返回雙方 + 警告 |
| **嵌入漂移** | 嵌入模型版本變更 | 標記舊嵌入版本，背景重新嵌入 |
| **跨語言事實誤合併** | 合併後信心下降 >30% | 自動拆分並標記 `cross_lingual_false_friend` |
| **語言偵測錯誤** | lingua-py 準確度 99.5%，已足夠可靠 | lingua-py 為主要偵測器；embedding voting 作為可選增強（未實作，因準確度已足夠） |
| **翻譯快取過期** | 快取翻譯與最新事實不一致 | TTL 過期後重新翻譯；事實版本變更時主動標記 `stale` 並於下次鞏固週期重新翻譯 |

### 15.3 故障復原

```python
class FMARecovery:
    """FMA 故障復原機制"""
    def on_crash_recovery(self):
        """從 WAL 恢復未完成寫入，重建索引，清理 orphaned 節點"""
        pass

    def on_oom_recovery(self):
        """緊急丟棄低優先級 EM 節點，強制壓縮 fold_level=0 情節，清空 KV Cache"""
        pass
```

---

## 16. 時間複雜度與資源估算

### 16.1 各操作時間複雜度

| 操作 | 時間複雜度 | 說明 |
|------|-----------|------|
| **WM 讀取** | $O(1)$ | 已在 context 中 |
| **向量檢索 (HNSW)** | $O(\log N)$ | $N$ = 記憶節點數 |
| **圖遍歷 (PPR)** | $O(k \cdot (V+E))$, $k \leq 200$ | $V,E$ = 圖節點/邊數 |
| **BM25/FTS5 搜尋** | $O(\|Q\| \cdot \log N)$ | $\|Q\|$ = 查詢詞數 |
| **RRF 融合** | $O(M \cdot \log M)$ | $M$ = 候選數 |
| **Cross-Encoder 重排序** | $O(M \cdot L^2)$ | $L$ = 序列長度 |
| **MLP 重要性評分** | $O(1)$ 常數 | <3ms |
| **Context 組裝** | $O(B \cdot \log B)$ | $B$ = 候選區塊數 |
| **記憶摺疊** | $O(E \cdot (C_{\text{MLP}} + C_{\text{LLM}}))$ | $E$ = 情節數 |
| **FSRS 衰減更新** | $O(1)$ per memory | 純數學 |
| **卡爾曼信任更新** | $O(1)$ per memory | 純數學 |
| **鞏固流水線** | $O(N \cdot C_{\text{LLM}})$ | 背景非同步 |
| **語言偵測** | $O(1)$ | lingua-py 常數 |
| **跨語言路由** | $O(S \cdot \log N_S)$ | $S$ = 語言分片數 |
| **跨語言事實合併** | $O(F \cdot \log F)$ | $F$ = 候選事實數 |
| **翻譯快取查詢** | $O(1)$ | LRU 快取 |

### 16.2 操作延遲估算

| 操作 | 目標延遲 | 備註 |
|------|----------|------|
| WM 讀取 | 0ms | 已在 context 中 |
| 情節向量搜尋 | <15ms | Qdrant HNSW |
| 情節圖搜尋 | <20ms | Kuzu 索引 |
| 語義圖搜尋 | <50ms | 多跳遍歷 + 驗證 |
| 單一情節攝取 | <200ms | 非同步，不阻塞 |
| Context 組裝 | <50ms | 區塊選擇 + 格式化 |
| MLP 評分 | <3ms | 純 CPU |
| RL 策略評估 | <5ms | 輕量 MLP |
| 記憶摺疊（10 情節） | <500ms | 含 LLM 摘要 |
| 鞏固（背景） | 1–60s | 取決於積壓量 |
| 語言偵測 | <1ms | lingua-py |
| 跨語言路由 | <10ms | 質心比較 + 分片選擇 |
| 跨語言事實合併 | <100ms | 10 個事實內 |
| 翻譯快取查詢 | <1ms | LRU 記憶體快取 |

### 16.3 儲存空間估算

| 記憶類型 | 每項儲存 | 縮放特性 |
|----------|----------|----------|
| 完整情節文字 | 1–5 KB | 線性（對話長度） |
| 情節摘要 | 200–500 B | ~5× 壓縮 |
| 關鍵事實 | 50–150 B/條 | ~20× 壓縮 |
| 語義事實 | 100–300 B | 每事實常數 |
| 嵌入向量 (1024d) | ~4 KB | 每向量 |
| 嵌入向量 (512d) | ~2 KB | 每向量 |
| 嵌入向量 (256d) | ~1 KB | 每向量 |
| 圖節點 + 邊 | 500 B – 2 KB | 線性（實體/事實數） |
| HNSW 索引開銷 | 嵌入 2–3× | 圖結構 |
| 翻譯快取 | ~500 B/條 | 線性（快取條目數） |

**總儲存預估（10 萬次互動）：**

| 階段 | 預估大小 |
|------|----------|
| 初始（全部完整儲存） | ~500 MB |
| 經摘要壓縮後 | ~150 MB |
| 經摺疊 + 事實提取後 | ~50 MB |
| 長期語義記憶 + 多語言翻譯 | ~15–25 MB |

### 16.4 記憶體（RAM）估算

| 組件 | 預估 RAM | 備註 |
|------|----------|------|
| WM (主代理) | ~200 KB | 4K tokens context |
| MLP 模型 | ~88 KB | 22K params × 4 bytes |
| RL 策略網路 | ~2 MB | 500K params |
| HNSW 索引（記憶體中） | ~100–500 MB | 取決於節點數 |
| KV Cache (Q4) | ~50–200 MB | 取決於快取數量 |
| 子代理 WM | ~50 KB each | 1K tokens context |
| BGE-M3 模型 | ~2 GB (GPU) / ~1 GB (CPU quantized) | 嵌入推理 |
| Cross-Encoder 模型 | ~500 MB | 重排序 |
| lingua-py 模型 | ~100 MB | 語言偵測 |
| **總計（典型部署）** | **~500 MB–1 GB (CPU) / ~3–4 GB (GPU)** | 不含 LLM 權重 |

### 16.5 GPU 需求

| 情境 | GPU 需求 |
|------|----------|
| 開發/測試 | 不需要（純 CPU） |
| 生產（嵌入生成） | 建議 GPU（加速 3–5×），CPU 可行 |
| 生產（Cross-Encoder 重排序） | CPU 可行，GPU 加速 |
| 生產（大規模多語言） | 建議 GPU，用於 BGE-M3 嵌入 |

---

## 17. 演算法選擇理由

### 17.1 篩選方法論

從三份報告涵蓋的 20+ 演算法中，依據四維加權準則篩選：

| 準則 | 權重 | 說明 |
|------|------|------|
| 量化績效 | 30% | 是否有明確的 precision/recall/latency 數據 |
| 整合相容性 | 30% | 是否能與其他選定演算法無縫協作 |
| 計算效率 | 25% | 是否能滿足即時性需求（<200ms） |
| 可複現性 | 15% | 演算法細節是否充分揭露 |

### 17.2 選定演算法總表

| 功能域 | 選定演算法 | 來源 | 選擇理由 | 核心指標 |
|--------|-----------|------|----------|----------|
| **記憶儲存架構** | Generative Agents Memory Stream | §4.1 algo | 自然語言記憶 + 時間戳 + 反思合成，25 代理人驗證 | 行為真實性顯著 |
| **記憶壓縮** | Learned Importance Scoring MLP | §4.2 algo | 0.786 recall @ 77% token 節省，<3ms，無 GPU | Recall 0.786 |
| **記憶檢索融合** | RRF + Coarse-to-Fine | memory.md | $k=60$ 多系統驗證；粗到細大幅降低大規模延遲 | NDCG@5 +104% |
| **圖增強檢索** | GAAMA PPR + Hub Dampening | §3 memory | PPR 提供結構化圖遍歷，樞紐抑制防熱門節點主導 | 精確圖檢索 |
| **信任與安全** | Bayesian Trust + Kalman Update | §4.3 algo + §2 memory | 貝氏可解釋不確定性 + Kalman 平滑更新 | Gap = 0.90 |
| **持續學習/抗遺忘** | FSRS 衰減 + 熵觸發清理 | §2 memory | 心理測量模型，計算量極低，支援間隔重複 | 純數學 O(1) |
| **記憶更新** | Memory Reconsolidation | §4.5 algo | 檢索後不穩定窗口，生物學啟發的優雅更新 | 4hr 窗口 |
| **技能/程序記憶** | Agent Skills Lifecycle | §9.5 algo | 首次系統性定義技能生命週期（LEARN→CONSOLIDATE→APPLY→REFINE），與摺疊互補 | 四階段框架 + 5 參數 |
| **三層階層** | HAMMER Three-Tier | memory-layer-design | 明確區分 WM/EM/SM + 轉換閘門 | 三層隔離 |
| **RL 淘汰策略** | HAMMER RL Policy | memory-layer-design | 自適應學習管理策略，克服硬性規則侷限 | <5ms 推論 |
| **Context 防爆** | HAMMER Token Budgeting + Paging | memory-layer-design | 多層壓縮 + 硬上限 + 分頁，完整防爆體系 | 5 級壓縮 |
| **嵌入策略** | WorldDB Composed Embedding | §7 memory | 注意力池化，無參數，內容定址與有效嵌入分離 | 無參數 |
| **多語言嵌入** | BGE-M3 Matryoshka | BAAI 2024 | 100+ 語言統一向量空間，Matryoshka 分維 | XNLI 86.2 |
| **語言偵測** | lingua-py | 2024 | 99.5% 準確度，100+ 語言，<1ms，無外部依賴 | 99.5% |

### 17.3 未選用演算法與理由

| 演算法 | 不選用理由 |
|--------|-----------|
| **EWC** (Elastic Weight Consolidation) | 僅適用於神經網路權重級別，與 LLM-based agent 記憶管理層級不匹配 |
| **Sliding Window / Heuristic Rules** | 無法適應不同使用情境，Recall 僅 0.45–0.52 |
| **Memory Replay** | 需儲存原始訓練資料，隱私與儲存成本高 |
| **Synthius-Mem** (6-domain JSON) | 領域特定性過強，作為通用記憶層過於複雜 |
| **MEMTIER PPO 權重訓練** | 實驗顯示權重未顯著變化，BM25 線性組合主導結果 |

---

## 18. 附錄：實作藍圖與監控

### 18.1 技術堆疊建議

| 組件 | 建議技術 | 替代方案 |
|------|----------|----------|
| Vector Store | Qdrant (自託管) | Milvus, pgvector |
| Graph Store | Kuzu (嵌入式) | Neo4j |
| Relational Store | SQLite + FTS5 | PostgreSQL |
| KV Cache | safetensors (Q4 量化) | 自訂二進位格式 |
| **多語言嵌入** | **BGE-M3 (1024d)** | E5-Mistral-Multilingual, LaBSE |
| **Cross-Encoder** | **bge-reranker-v2-m3** | Qwen3-Reranker-4B, Cohere Rerank 3 |
| **語言偵測** | **lingua-py** | fastText, CLD3 |
| **多語言分詞** | **jieba + fugashi + kiwipiepy + farasa**（混合語言：per-segment `_split_by_script()`） | SpaCy, Stanza |
| MLP 推論 | ONNX Runtime | PyTorch JIT |
| 編排引擎 | Rust (高效能) | Python + asyncio |
| LLM 服務 | OpenAI / Anthropic API | 本地 vLLM |

### 18.2 漸進式採用路徑（7 階段）

| 階段 | 範圍 | 價值 |
|------|------|------|
| **Phase 1** | WM Context Assembly 取代平面聊天歷史 | 立即獲得 token 預算控制 |
| **Phase 2** | EM 向量檢索 + 語言標記 | 跨回合記憶召回 + 語言感知 |
| **Phase 3** | 圖儲存 + 跨情節連結 + PPR 遍歷 | 關聯式記憶推理 |
| **Phase 4** | SM 鞏固流水線 + 跨語言事實合併 | 長期知識累積 + 多語言冗餘消除 |
| **Phase 5** | 記憶摺疊 + 子代理隔離 + 跨語言摺疊 | 多代理安全協作 + 記憶壓縮 |
| **Phase 6** | RL 策略自優化 + 語言偏好學習 | 自適應記憶管理 + 個人化 |
| **Phase 7** | 跨語言路由 + 翻譯快取 + KV Cache 分頁 | 跨語言即時檢索 + 低延遲 |

### 18.3 監控指標

核心監控透過 `performance_recorder` callback（記錄各階段延遲，merge 至 `performance_diagnostics`）與 `FMARecovery.health_check()`（節點數、洩漏檢測、碎片檢測、過度摺疊、投毒掃描、檢索品質）提供。以下為建議的監控指標與目標值，可透過外部 logging/metrics 系統（Prometheus / Grafana / OpenTelemetry）整合：

| 指標 | 目標值 | 警報閾值 | 資料來源 |
|------|--------|----------|---------|
| 檢索 Recall@5 | >0.75 | <0.60 | `performance_recorder`（需外部計算） |
| 檢索延遲 (p95) | <50ms | >200ms | `performance_recorder` |
| Token 使用率 | 60–85% | >95% | `TokenBudget.usage_ratio` |
| 壓縮比（摺疊後/原始） | <0.30 | >0.60 | `CompressionManager` |
| 信任分離度 | >0.85 | <0.70 | `PoisoningDetector` |
| 記憶投毒偵測率 | >90% | <80% | `health_check().poison_count` |
| Context 預算使用率 | 60–85% | >95% | `TokenBudget` |
| 子代理摺疊率 | >80% | <50% | `LifecycleManager` |
| 鞏固流水線延遲 | <60s | >300s | `ConsolidationReport.total_duration_ms` |
| 語言偵測準確率 | >99% | <97% | lingua-py（內建 99.5%） |
| 跨語言事實合併精確率 | >0.90 | <0.80 | `FactMerger`（誤合併檢測） |
| 翻譯快取命中率 | >0.70 | <0.50 | `_phase_translation_cache` |
| 記憶節點數 | <100 萬 (EM) | >120 萬 | `health_check().node_count` |
| 檢索品質 | avg_results 穩定 | drop >50% | `get_quality_metrics().quality_drop` |

### 18.4 部署模式

| 模式 | 描述 | 硬體需求 |
|------|------|----------|
| **Embedded** | 全進程內：SQLite + Kuzu + 記憶體向量索引 | 邊緣裝置 (24GB+ RAM) |
| **Standalone** | 單一伺服器：本地 Qdrant + Kuzu + BGE-M3 | 單 GPU 伺服器 |
| **Distributed** | 分離服務：向量、圖、關聯各自獨立 | 叢集 |

---

## 參考文獻

本設計綜合以下來源：

1. **agent_memory_algorithm.md** — Agent Memory 關鍵演算法分析報告 (2026)
2. **memory-layer-design.md** — HAMMER: Hierarchical Agentic Memory Management Engine (2026)
3. **memory.md** — AI 代理記憶管理演算法實作規格書 (2026)
4. Park et al., "Generative Agents: Interactive Simulacra of Human Behavior", UIST 2023
5. Yong Sun, "Learned Importance Scoring for Adaptive Memory Compaction", SSRN 2025
6. Bhardwaj, "SuperLocalMemory: Privacy-Preserving Multi-Agent Memory", SSRN 2025
7. Kirkpatrick et al., "Overcoming Catastrophic Forgetting in Neural Networks", PNAS 2017
8. Lee, Nader, Schiller, "An Update on Memory Reconsolidation Updating", TiCS 2017
9. Wu & Zhang, "Agent Skills from the Perspective of Procedural Memory", TechRxiv 2025
10. MemArchitect / GAAMA / HyperMem / WorldDB / MEMTIER (2026, ArXiv)
11. BAAI, "BGE-M3: Multi-Lingual, Multi-Granularity Text Embedding", ArXiv 2024
12. Kusupati et al., "Matryoshka Representation Learning", NeurIPS 2022
13. lingua-py, "The most accurate natural language detection library", GitHub 2024
14. Conneau et al., "Unsupervised Cross-lingual Representation Learning (XLM-R)", ACL 2020
15. Feng et al., "Language-agnostic BERT Sentence Embedding (LaBSE)", ArXiv 2020

---

> **文件結束** — FMA v3.0: Fractal Memory Architecture（全模組強化整合版）
>
> 本設計涵蓋 18 章、40+ Mermaid 圖表、80+ 數學公式、
> 14 個選定演算法、60+ 參數配置、完整資料結構定義與邊界條件處理。
