# Fractal Memory 補足實作計畫（Fractal Memory Completion Plan）

| 項目     | 內容                                                                                                                       |
| -------- | -------------------------------------------------------------------------------------------------------------------------- |
| 文件狀態 | 工作计划（2026-12-27 建立；非契約、非規格）                                                                                |
| 目的     | 把 FMA v3.0 移植後剩余的 Fractal Memory 缺口收斂為可執行、可檢核、可追蹤、可續接的任務清單                                 |
| 權威順序 | `contracts/` ＞ `docs/Fractal_Memory_Spec.md` ＞ 本計畫；`docs/fractal-memory-architecture.md`（FMA v3.0）僅為設計背景引用 |
| 上位文件 | `docs/UKMA_v0.2.0_Full_Spec.md`                                                                                            |
| 驗收指令 | `cargo fmt --all`・`cargo clippy --workspace --all-targets -- -D warnings`・`cargo test --workspace --all-targets`         |

> **治理声明**：本计划不改变任何 wire-level 语义。凡标记 `[WIRE]` 的任务改变 public API 行为，
> 依 repo 规则（copilot-instructions：**Ask for explicit architecture approval before changing
> wire-level public API semantics**）必须先取得明确架构核准，核准记录写入本文件的检查点日志。
> 未核准前，`[WIRE]` 任务停留在 `blocked` 状态，不开始实作。

---

## 0. 续接协议（中断可续接的唯一机制）

工作树是唯一记录。任何新 session 接手时，**不得**依据对话transcript重建状态；必须：

1. 读本文件的检查点日志（§5）找最后一个 `done` 任务；
2. 对每个标记 `done` 的任务，用其「检核命令」重跑验证（green 才算 done；
   transcript 声称完成但测试不绿＝回退为 `in-progress`）；
3. 用 `git status --porcelain`（含 `??` untracked）＋内容 grep 确认产出档案在树
   （曾发生「transcript 说做了、实际已落盘」与「以为做了、实际没落盘」两种误判）；
4. 把当前任务改为 `in-progress` 再继续。

每个任务的状态语义：

| 状态          | 含义                                                   |
| ------------- | ------------------------------------------------------ |
| `todo`        | 未开始                                                 |
| `in-progress` | 进行中（同时最多一个）                                 |
| `blocked`     | 被外部闸门挡住（架构核准／模型资产），挡住原因写入日志 |
| `done`        | 检核命令全绿且产出已提交                               |
| `closed`      | 评估后明确不做（关闭理由写入日志，防止被再次「发现」） |

---

## 1. 阶段总览与依赖

```mermaid
flowchart LR
    A3["P1: 消费端闭环<br/>FC-A3-1..3"] --> A12["P2: 检索接线<br/>FC-A1・FC-A2"]
    A12 --> B["P3: wire 变更（需核准）<br/>FC-B1..B3"]
    B --> C1["P4: MLP 训练管线<br/>FC-C1"]
    C2["P4: 资产分发<br/>FC-C2/C3/C4"] --> D1["P5: 物理分片<br/>FC-D1"]
    C2 --> C3["P4: reranker"]
```

依赖规则：P2 依赖 P1（原语先有消费者）；P3 独立于 P1/P2 的核准流程可并行推进；
P4 各任务彼此独立；FC-D1 依赖 FC-C2（单一向量空间下分片才有语义）。

---

## 2. P1 — 消费端闭环（已移植原语接入 service 层；纯 Rust，无 wire 变更）

> 动机：`retention_stage`、`is_over_folded`、`merge_fragments`、`false_friend_check`、
> `promotion_score`、`detect_language`、`matryoshka_truncate`、`BaselineScorer` 目前是
> 已测试的 library API、没有产品调用者。「没有呼叫者」与「无法被呼叫」是不同的发现——
> 每个接线任务必须先回答「哪个问题因此有了答案」，答不出来的接線任务改为 `closed`
> 并在日志写明理由（避免为凑数制造第二条漂移路径）。

### FC-A3-1 retention 阶梯接入 maintenance

- **目标**：`memory-domain/src/service/maintenance.rs` 的 sweep/维护路径按
  `fsrs::retention_stage` 输出保留阶段（Full／FactsOnly／PurgeCandidate／RetainedByReference），
  而非只有单一 TTL 口径。
- **落点**：`service/maintenance.rs`（sweep 决策）＋ `fsrs.rs`（已就位）。
- **回答的问题**：子代理旧 episode 的「压缩为仅关键事实」何时发生——目前无答案。
- **测试**（Rust，正/负/失败路径）：
  - 正：0.5h/12h/25h/8d 年龄＋有/无再参照 → 四个阶段各命中；
  - 负：未来时间参照拒绝（`ReferenceInFuture`）；
  - 失败：PurgeCandidate 但 sweep dry-run 时不动记录。
- **检核**：`cargo test -p memory-domain --lib maintenance fsrs` 全绿。
- **预估**：0.5 天。

### FC-A3-2 folding 预设评分器接线

- **目标**：`folding::decide` 的呼叫端（`context-engine` 内部与 `memory-domain` 折迭路径）
  在未接训练模型时改用 `scorer::BaselineScorer` 产生 `model_score`，
  fallback 记录从 `ModelAbsent` 变为如实区分「无模型但有基线」与「无模型且基线不可用（特征不完整）」。
- **约束**：`BaselineScorer` 文件声明已写明「heuristic 非训练、不得引用为 ML-003 证据」——
  接线不得把这个声明洗掉（provenance 随值传播）。
- **测试**：完整特征向量→基线分进入 decide；不完整向量→诚实 fallback 且 level 仍由
  importance 决定；基线分与安全网冲突时安全网赢。
- **检核**：`cargo test -p context-engine --lib` 全绿。
- **预估**：0.5 天。

### FC-A3-3 consolidation Align stage 接入合并公式与 false-friend 守卫

- **目标**：`consolidation.rs` 的 Align/Calibrate 之间，等价声明合并后调用
  `facts::merge_confidence` 计算合并信心、`facts::false_friend_check` 守卫；
  drop > 30% 的合并产出 `cross_lingual_false_friend` 标记并拆分（保留双方为独立声明）。
- **回答的问题**：跨语言同义声明合并的信心从哪来、误合并怎么自我修正——目前无答案。
- **测试**：正（双源 0.5/0.5 → 0.75）；负（校准后 drop 35% → 拆分＋标记）；
  失败（空信心集拒绝）；Promote 提交点后 WarmCache 失败不回滚已提交事实（既有不变量不破坏）。
- **检核**：`cargo test -p memory-domain` 全绿（含 w25_semantic_processor）。
- **预估**：1 天。

---

## 3. P2 — 检索接线（纯 Rust，无 wire 变更）

### FC-A1 语言偏好的检索端自动优先

- **目标**：`service/search_ops.rs` 排序阶段聚合 session turns 的语言计数
  → `language::preferred_language()` → 偏好语言命中时 `lang_match` 加权提升。
- **约束**：偏好聚合以不可变 turns 为唯一事实来源（不新建可漂移的偏好存储）；
  显式用户设定仍赢过学习先验（既有语义不变）。
- **测试**：正（zh-Hant 偏好 80% → 中文结果先于英文同分结果）；
  负（无历史 → 无偏好、排序不变）；边界（P 恰在 0.7 → 按注册语义处理并断言）。
- **检核**：`cargo test -p memory-domain`（含 search/retrieval_v2 系列）全绿。
- **预估**：1 天。

### FC-A2 跨语言 BM25 的 translation-max

- **目标**：lexical channel 对有 `translations[]` 的事实取
  `max(BM25(translation), BM25(original))`（FMA §5.2.5 语义），不改变无翻译事实的行为。
- **落点**：`memory-domain/src/search.rs` lexical 通道；翻译文本来自 fact 的
  translations（verified 翻译优先；未验证翻译是否计分——决策点，默认**计分但降权**，
  理由写入实现注释）。
- **测试**：正（中文查询命中英文 fact 的 zh 翻译）；负（未验证翻译不计满分）；
  边界（空 translations → 与今日行为逐字节相同）。
- **检核**：`cargo test -p memory-domain` 全绿。
- **预估**：1 天。

---

## 4. P3 — wire 变更（`[WIRE]`：每项独立架构核准闸门）

### FC-B1 `[WIRE]` 使用者回馈信号 op

- **目标**：让 `UserSignal` 有持久化写入口（新 op 或扩展既有 op request schema）。
- **前置**：架构核准。核准内容须覆盖：operation_id 命名、scope 归属、
  request/response schema、事件（若有）、幂等语义、4 fixtures。
- **完整注册流程**（缺一不可）：wire $defs → registry 15 栏位 → 4 fixtures →
  event 注册（若有）→ counts 更新 → codegen 再生 → `ukma-contract-check` 通过 →
  再现性两趟 hash 相同。
- **测试**：contract tests＋mapi_matrix ratchet 更新。
- **检核**：`cargo test -p ukma-contract-check`＋`cargo test --workspace` 全绿。
- **预估**：核准后 1–2 天（流程成本大于编码成本）。

### FC-B2 `[WIRE]` 多语 FoldedResult

- **目标**：折叠结果携带 `summary.primary/secondary[]`＋`language_distribution`
  （FMA §4.7 结构）。
- **前置**：架构核准（response schema 扩展属 wire 变更）。
- **测试**：schema fixtures＋单语退化（secondary 空）行为锁定。
- **预估**：核准后 1 天。

### FC-B3 `[WIRE]` 跨语言信任乘积链

- **目标**：trust 计算乘入 `ω_lang_src × ω_trans`（§8.6；常数 0.95/0.90 已存在）。
- **前置**：架构核准（信任语义属行为变更）。
- **测试**：常数回归（0.95×0.90=0.855）＋未跨语言时因子为 1.0 的不变量。
- **预估**：核准后 0.5 天。

---

## 5. 检查点日志（续接的唯一状态源）

> 每次任务状态变更时更新本表；`证据` 栏填检核命令与日期。

| 任务    | 状态     | 日期       | 证据（检核命令＋结果摘要）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | 备注                                                                                                                                                                                                                                                                                                                             |
| ------- | -------- | ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| FC-A3-1 | `done`   | 2026-12-27 | `cargo test -p memory-domain --test maintenance` 7/7 ok；lib 305 ok                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | `Episode.last_referenced_at`（serde-additive）＋`mark_referenced`＋`retention_ladder_scan`（唯读谘询；不加 JobKind——封闭集变更属注册流程）。`last_review` 不可替代（maintenance 自己刷新它）                                                                                                                                     |
| FC-A3-2 | `closed` | 2026-12-27 | 评估记录：grep 证实生产代码无完整 22 维 `FeatureVector` 生产者                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | fold 路径已消费 `item_importance`＋确定性 `classify`；强行接线需捏造特征＝第二条重要性计算。`BaselineScorer` 的真实消费者在 FC-C1                                                                                                                                                                                                |
| FC-A3-3 | `done`   | 2026-12-27 | `cargo test -p memory-domain --test p6_matrix` 14/14 ok；`-p memory-extraction --lib` 95 ok                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | merge_engine Merge 改用 `merge_confidence`（0.85 非旧平均 0.6）；Align 产出真实合并组、Calibrate 独立源公式＋`false_friend_check`（qualifier 冲突组保守校准至最弱成员）                                                                                                                                                          |
| FC-A1   | `done`   | 2026-12-27 | `cargo test -p memory-domain --lib` 305 ok；workspace check＋fmt OK                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | `confident_preferred_language`（P≥0.7）；`rerank_and_fuse` per-document lang factor＋`preferred` 参数（重排不排除）；偏好来源为可见语料分布（诚实 proxy，report.defaults 可审计）                                                                                                                                                |
| FC-A2   | `done`   | 2026-12-27 | `cargo test -p memory-domain` 全绿（lib 311＋index 7＋extraction 17，含 `an_accepted_translation_becomes_searchable_and_is_not_duplicated` 与 `rank_fields_score_by_the_maximum_variant_not_a_concatenated_blend`）；contract-check 24437/24437；workspace check＋clippy OK                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | 生产者＋max 计分双完成：`ExtractionProposal.translation`（additive）→ review 核准 → `MemoryItem.translations` → `indexed_text()` 召回＋`MemoryIndex` rank fields（§5.2.5：每语言变体独立 BM25 field，取 max 而非串接稀释；无翻译文档走单 field 旧路径逐字节不变）。wire schema 已重生成（additive，架构核准已覆盖 P3 wire 批次） |
| FC-B1   | `done`   | 2026-12-27 | `cargo run -p ukma-contract-check` 24437/24437；`cargo test -p memory-domain --test user_signal` 5/5；workspace clippy/test OK                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 架构核准已給。`memory.user_signal_record`（MAPI-54）完整註冊：wire $defs＋per-op schemas＋registry 15 欄位＋6 fixtures＋counts 61/335＋codegen 再生（TS/Go/Python/MCP）。`MemoryItem.user_signals` append-only（§3.5）；Unknown/跨租户一律 named NotFound。测试：正/負/授權/持久化 round-trip 四路徑                             |
| FC-B2   | `done`   | 2026-12-27 | `cargo test -p memory-domain --test p5_contracts` 23/23；contract-check 全過                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | 架构核准已給。`FoldedResult` additive 三欄位：`summary_secondary`（空——fold 無翻譯生產者，不捏造）、`language_distribution`（源項語言標籤實算）、`dominant_language`（最大組、字母序 tie-break）。單語退化與多語分佈兩測試鎖定                                                                                                   |
| FC-B3   | `done`   | 2026-12-27 | `cargo test -p memory-domain --lib` 308 ok（含 2 新测试）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | 架构核准已給。`cross_lingual_trust_factor`（§8.6）：同語言 1.0、跨語言 0.95×0.90=0.855；`rerank_and_fuse` 對跨語言命中乘入 trust，report.defaults 記錄 `cross_lingual_trust` 可審計。不变量測試：同語言分數逐位不變                                                                                                              |
| FC-C1   | `done`   | 2026-12-27 | 训练管线（前记）＋本轮 Rust 侧完成：(a) `embedding_engine::MlpScorer`（feature `onnx`）——22 维 §22.2 固定序验证（不完整/非有限向量 named refusal，§22.2 不得补零）、错误图 named refusal（无 `features` 输入即拒绝）、FP32/FP16 原生读取、无 ORT 时 `MODEL_UNAVAILABLE` 降级；manifest 新 kind `scorer`＋`folding-mlp` 条目（独立 `scorer_models/` 根，永不进 embedder 自动解析目录）；(b) `context_engine::scorer::promotion_gate`（`QualityReport`＋`promotion_decision`）：训练域一律拒绝（标签泄漏教条编码）、产品域须 ≥200 样本且严格胜过基线。**检核**：`-p embedding-engine --features onnx --lib` 78 绿（含 scorer 4 新测试）；`-p context-engine --lib scorer` 9 绿；`-p ukma-cli --lib setup::model` 9 绿；workspace fmt/clippy/test 全绿。**部署侧验收（同日第二轮）**：(c) 真实训练运行完成——`train_folding_mlp.py` 产出 79259 bytes、sha256 `ec37d529…93fdb`，已钉选入 manifest（url 仍空＝网络路径维持 fail-closed；溯源声明：运营者自训字节、非第三方认证；重训有意变更 digest）；(d) `ukma model install folding-mlp --from` 真实安装 verified（`~/.codegraph/scorer_models/folding-mlp`，pinned digest 对实际字节匹配）；(e) live 烟测 `real_folding_mlp_scores_the_installed_model` PASS（真实字节 score=0.9996、确定性、短向量拒绝）；(f) 量测能力 `scorer::measure_quality`（recall@k of referenced、双 scorer 闭包、不完整向量/拒绝型 scorer named refusal）＋3 新测试。**检核（第二轮）**：`-p context-engine --lib` 48 绿；`real_models` 环境闸门 live 测试 PASS | 剩余一项是**数据采集流程**而非代码/资产缺口：产品域真实 session 流量在本环境不存在，`promotion_gate` 在运营者以真实流量产出 ≥200 样本报告前一律拒绝（设计如此），`BaselineScorer` 继续运行。量测工具链（harness＋gate＋live consumer）已就绪。训练域指标（含 held-out AUC≈1.0 伪影）依计划不得引用为检索质量证据                 |
| FC-C2   | `done`   | 2026-12-27 | 权重入 ledger＋ORT 闸门（前记：bge-m3-int8 钉选验证、`setup::model` 8/8、`real_models.rs` 3/3 PASS）。本轮两段式检索实作：`MemoryIndex` 维护粗筛空间（256d per-kind HNSW，`COARSE_OVERFETCH=4` 扩充召回）＋`two_stage_vector_rank`（粗筛→**全维**重打分，截断维分数永不出厂＝`truncation_status` 语义）＋`search_ops` 接线（`report.defaults` 记 `two_stage_vector` 可审计）；`Hnsw::vector`/`VectorSpaceManager::vector` 存取子。**检核**：`-p memory-domain --lib` 318 绿（含 5 个 two-stage 新测试：粗/细区分、remove 双空间同步、零前缀不捏造、单级索引 None 回退）；workspace fmt/clippy/test 全绿                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | 边界语义：fine 维不存在更小的已注册 Matryoshka 前维时索引维持单级（`two_stage_vector_rank` 回 `None`，调用方走原 `vector_rank` 路径逐字节不变）；零范数前缀向量只留细维空间（诚实召回损失，不以捏造前缀掩盖）                                                                                                                    |
| FC-C3   | `done`   | 2026-12-27 | 权重分发（前记：fp16 monolith 自转＋钉选＋`--from` 离线安装 verified）。本轮 session 实作：`embedding_engine::RealOnnxReranker`（feature `onnx`）——sequence-classification session、`Tokenizer::tokenize_pair` pair-encoding seam（`HfTokenizer` 覆写为模型族正确包裹 `<s>A</s></s>B</s>`＋`token_type_ids` 0/1 分段；默认 fallback 为拼接＋分段、诚实标注非模型正确）、FP16 logits 原生读取（`half` feature，FP32 图同路径）、非 cross-encoder 图/无可合成输入 named refusal、无 ORT 降级 `MODEL_UNAVAILABLE`；`ukma-composition::attach_reranker`（`UKMA_RERANKER_MODEL` 显式 opt-in，与 `attach_cjk_analyzer` 同一纪律；未注册模型/缺 model.onnx/缺 tokenizer 一律 named startup error，从不静默降级为无 reranker）。**检核**：`-p embedding-engine --features onnx --lib` 78 绿（含 reranker 2 新测试）；`-p ukma-composition --features onnx` check OK；workspace 全绿。**部署侧验收（同日第二轮）**：live 烟测 `real_cross_encoder_reranks_relevant_first` 对真实 FP16 provisioned 权重 PASS——relevant=0.9989 vs irrelevant=0.0000（sigmoid 有界、确定性、错误 profile 拒绝均锁定），环境闸门＝provisioned `scorer/reranker` 目录或 env 覆盖＋`ORT_LIB_LOCATION`，缺环境时 SKIP 不伪报。**测试基建修复（同日第三轮）**：(1) 三个 `load_without_runtime_library…` 单元测试的 `remove_var("ORT_LIB_LOCATION")` 改为 save→remove→restore（不还原会毒化同进程后续测试——已实测复现）；(2) ort 每进程只允许一个 Environment（第二次 `build()` 报 "only one environment is allowed per process"，映射为本仓 `MODEL_UNAVAILABLE`）——`open_session` 改为 `shared_environment()`（`OnceLock` 进程级共享），`real_models` 二进制两个 live session 测试同进程共存 PASS（folding-MLP score=0.9996＋cross-encoder relevant=0.9989/irrelevant=0.0000）。**最终验收**：clippy 0＋workspace 259 个 test binary 全 ok                                                                                                                                                                                                                                                                                            | 旧命名偏差「live 烟测未跑」已解除（见检核）。`RealOnnxEmbedder::rerank` 的内积计分保留为旧路径。溯源诚实：钉选字节由运营者自转换认证，非第三方认证                                                                                                                                                                               |
| FC-C4   | `done`   | 2026-12-27 | 决策＝(a) higher-layer 分析路径（理由见 §6 FC-C4）。实作：`memory_domain::search::CjkAnalyzer` port＋`tokenize_with`（默认逐字符＝历史行为逐字节不变）；`MemoryIndex`/`MemoryService`/skill 投影/查询路径四处同分析师接线；`ukma-composition::cjk::JiebaCjkAnalyzer`（jieba-rs 0.7）＋`attach_cjk_analyzer`（`UKMA_CJK_ANALYZER` opt-in）；domain 313 lib 绿＋composition 26 绿（含 e2e 词级检索）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | **命名偏差**：闸门是显式 env opt-in，非 `needs_cjk_analyzer()` 脚本标记自动挂载——分词是索引合约的一部分，按内容语言自动改分词＝静默重分割陷阱（deployment 决策归 deployment）。原评估中「memory-domain L2-pre 约束」系层级误标（memory-domain 是 L3）；port 路径下该冲突不存在                                                   |
| FC-D1   | `done`   | 2026-12-27 | 分片宣告＋路由契约实作：`storage_ports::sharding`（`language_shard`＝FNV-1a 确定性映射，`None`→shard 0 非随机，空分片集拒绝；`DEFAULT_LANGUAGE_SHARD_COUNT=4` 为契约常量）；`VectorPort::shard_count` 宣告（默认 1＝探测事实，adapter 物理分片才覆写）；router `with_vector_shards`/`vector_shard_for`/`assert_vector_shards`（宣告超过 adapter 物理分片＝named refusal，`assert_ready` 对必需 Vector port 强制执行）；`memory_domain::language::LANGUAGE_SHARD_COUNT` 升为契约常量引用＋`shard_of`（防第二套分片规则漂移）。**检核**：`-p storage-ports --lib` 12 绿（含 sharding 4 新测试）；`-p storage-router` 21 绿（含 2 新分片测试）；`-p memory-domain --lib language` 17 绿；workspace 全绿。**部署侧验收（同日第二轮）**：`storage_ports::sharding::ShardedVectorStore`——真实物理分片 adapter：写入按 `ukma.language` metadata 逐 item 路由到唯一子 store（分区是物理事实）、搜索扇出合并（与非分片结果逐项相等：分区改布局不改答案）、删除扇出（路由表＝第二事实源，拒绝）、空分片集构造拒绝；router 测试改用真实 store（非替身）验证 4 分片声明通过 `assert_ready`。**检核**：`-p storage-ports --lib sharding` 8 绿（含 4 新物理分片测试）；`-p storage-router` 全绿                                                                                                                                                                                                                                                                                                       | 旧命名偏差「无物理分片可声明」已解除：`ShardedVectorStore` 就是可声明 >1 的物理 adapter；是否启用仍是部署决策（现有内建 adapter 维持诚实的 1 分片宣告，分片由部署者以组合方式显式挂载——与 CJK/reranker 同一 opt-in 纪律）。原阻塞理由「缺 ORT 验证环境」已过时（FC-C2 已装 ORT）                                                 |
| FC-D2   | `closed` | 2026-12-27 | 评估记录：window 冗余存储违反单一事实原则                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | 明确不做                                                                                                                                                                                                                                                                                                                         |
| FC-D3   | `closed` | 2026-12-27 | 评估记录：FMA 自身文献否定 RL/PPO；ShadowRlPolicy 足够                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | 明确不做                                                                                                                                                                                                                                                                                                                         |
| FC-D4   | `closed` | 2026-12-27 | 评估记录：无标注环境 NDCG 校准易过拟合                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | 明确不做                                                                                                                                                                                                                                                                                                                         |

---

## 6. P4/P5 — 资产与结构类（摘要）

### FC-C1 训练版 MLP 权重（依赖 FC-B1 或 session turns 自动标注）

- 标注源：immutable session turns 的「曾被再参照」事实（`was_referenced` 特征的 ground truth）。
- 交付：20K MLP（22 维输入，[128,128] 隐藏层）ONNX 导出＋`ukma model install` 分发；
  `BaselineScorer` 插槽替换点已留（同签名）。
- 检核：模型档 digest 入 registry；接线后 fallback 状态从「基线」升级为「训练模型」；
  检索质量对比须在**产品域**（真实 session 流量）而非训练样本上量测。
- **进度（2026-12-27 第二轮）**：训练运行完成并钉选（sha256 `ec37d529…93fdb`，
  离线 `--from` 安装 verified）；`MlpScorer` live 烟测对真实字节 PASS；
  `scorer::measure_quality`（recall@k）＋`promotion_gate` 就绪。
  **剩余**：产品域真实流量采集（运营者流程）——量测工具链已备，gate 在
  真实报告前一律拒绝。

### FC-C2 BGE-M3 出厂 provision ＋ Matryoshka 双索引

- 交付：BGE-M3 权重入 provisioning ledger；检索两段式（256d 粗筛 → 1024d 精排），
  `matryoshka::truncate` 已就位；截断维度的质量闸门用本地测试（`truncation_status` 语义）。

### FC-C3 cross-encoder reranker 模型

- 交付：bge-reranker-v2-m3 权重分发＋`RealOnnxEmbedder` 的 rerank session；
  未 provision 时维持 `MODEL_UNAVAILABLE` 诚实降级（注册表已立）。
- **进度（2026-12-27）**：权重分发完成（fp16 monolith 自转＋manifest 钉选＋
  `--from` 离线安装 verified）。
- **进度（2026-12-27 第二轮，旧命名偏差已解除）**：pair-encoding cross-encoder
  runtime 已实作——`embedding_engine::RealOnnxReranker`（sequence-classification
  session、`tokenize_pair`＋`token_type_ids` 分段、FP16 logits 原生读取）＋
  `ukma-composition::attach_reranker`（`UKMA_RERANKER_MODEL` opt-in）。
  live 烟测对真实 FP16 provisioned 权重 PASS（relevant=0.9989 vs
  irrelevant=0.0000）。`RealOnnxEmbedder::rerank` 的内积计分保留为旧路径；
  钉选字节由运营者自转换认证，非第三方认证。

### FC-C4 CJK 分词器（决策已定并完成）

- 交付：Rust 生态 CJK 分析器（如 jieba-rs 级）接入分析路径。
- **决策记录（2026-12-27）**：三选一中原方案 (b)「破层」与 (c)「维持单字粒度」
  被否决，选 **(a) higher-layer 分析路径**，理由：
  1. repo 规则「Domain models independent of concrete implementations, use
     ports/traits」——字典驱动分词器（jieba-rs，含 ~5MB 词典数据）是具体实现，
     不应进入 domain；
  2. (b) 的两个落点都违反成文依赖规则：memory-domain（L3）应保持薄依赖，
     retrieval-engine（L2b）明文「只依赖 storage-ports／契約」；
  3. (b) 会把分词烧进索引格式且无部署侧控制——所有既有索引的分数静默漂移；
     (a) 是 additive：默认（不挂分析师）＝历史逐字符行为逐字节不变，挂载是
     显式部署决策（`UKMA_CJK_ANALYZER`），与 EmbeddingPort/CompileAuthorPort
     同一纪律。
     原评估中「与 memory-domain L2-pre 约束冲突」系层级误标（memory-domain 是
     L3；L2-pre 是 context-engine/indexing-engine），port 路径下该冲突不存在。
- 实作落点：`memory_domain::search::CjkAnalyzer`（port）＋`tokenize_with`；
  `MemoryIndex`（`set_cjk_analyzer`，rebuild 前挂载）；`MemoryService`
  （`with_cjk_analyzer`）；查询路径（search/skill_find/context 三处）与索引
  路径共用同一分析师；`ukma-composition::cjk::JiebaCjkAnalyzer`（jieba-rs）
  ＋`attach_cjk_analyzer`（env opt-in）。
- **命名偏差**：闸门为显式 env opt-in，非 `needs_cjk_analyzer()` 脚本标记自动
  挂载——分词是索引合约的一部分，按内容语言自动改分词＝静默重分割陷阱；
  脚本标记继续作为 status 标记存在。

### FC-D1 per-language 物理分片＋质心路由（依赖 FC-C2）

- 交付：Vector port 分片宣告＋storage-router 配合＋查询语言路由；
  `LANGUAGE_SHARD_COUNT=4` 逻辑常量升级为物理事实。
- **状态更正（2026-12-27）**：FC-C2 的权重入 ledger 已完成，但 **D1 不会自动
  跟进**——D1 的剩余工作是实作本身（分片宣告＋路由），且其验证需真实向量：
  本环境无 ORT runtime，物理分片在 HashEmbedder 上仍不可验证。前置条件从
  「缺权重」更正为「缺 ORT 验证环境＋分片实作」。
- **完成（2026-12-27 第二轮）**：分片宣告＋路由＋物理分片 adapter 全部落地：
  `storage_ports::language_shard` 契约＋`VectorPort::shard_count` 宣告＋
  router fail-closed 闸＋`ShardedVectorStore`（写入逐 item 物理路由、搜索
  扇出合并与非分片逐项相等、删除扇出）。「逻辑常量」已升级为「契约事实＋
  可声明的物理分片」；是否启用分片仍是部署决策（内建 adapter 维持诚实的
  1 分片宣告，分片由部署者组合挂载）。

---

## 7. 追踪矩阵（任务 ↔ 依据 ↔ 测试锚点）

| 任务    | FMA 依据（设计背景）                  | 既有原语落点                                        | 测试锚点（现有档，扩展不新建）                                     |
| ------- | ------------------------------------- | --------------------------------------------------- | ------------------------------------------------------------------ |
| FC-A3-1 | `fractal-memory-architecture.md` §7.4 | `memory-domain/src/fsrs.rs::retention_stage`        | `crates/memory-domain/tests/maintenance.rs`                        |
| FC-A3-2 | 同上 §4.3                             | `context-engine/src/scorer.rs`                      | `context-engine` 各模块 `#[cfg(test)]`                             |
| FC-A3-3 | 同上 §10.5/§15.2                      | `memory-domain/src/facts.rs::merge_confidence`      | `tests/w25_semantic_processor.rs`                                  |
| FC-A1   | 同上 §10.6                            | `memory-domain/src/language.rs::preferred_language` | `tests/retrieval_v2.rs`                                            |
| FC-A2   | 同上 §5.2.5                           | `facts::Translation`＋search lexical                | `tests/retrieval_v2.rs`                                            |
| FC-B1   | 同上 §3.5 user_signal                 | `facts::UserSignal`                                 | registry 注册后新建 fixtures（流程内）                             |
| FC-B2   | 同上 §4.7                             | `domain::FoldedResult`                              | schema fixtures（流程内）                                          |
| FC-B3   | 同上 §8.6                             | `trust.rs` 常数                                     | `memory-domain` trust 测试                                         |
| FC-C1   | 同上 §4.3                             | `scorer::BaselineScorer` 插槽                       | `embedding-engine/tests/model_registry_e2e.rs`                     |
| FC-C2   | 同上 §10.3/§10.4                      | `matryoshka.rs`＋`models/manifest.json`（已钉选）   | `ukma-cli setup::model` 测试＋`embedding-engine/tests/`            |
| FC-C3   | 同上 §5.1                             | `reranker.rs`＋`models/manifest.json` 条目          | `embedding-engine/tests/real_models.rs`                            |
| FC-C4   | 同上 §10.2                            | `search::CjkAnalyzer` port＋`composition::cjk`      | `memory-domain` search/index 测试＋`ukma-composition` cjk/e2e 测试 |
| FC-D1   | 同上 §10.4                            | `language.rs::LANGUAGE_SHARD_COUNT`                 | `memory-domain/tests/scale_contract.rs`                            |

---

## 8. 不做清单（防止重复发现）

以下已评估并**明确关闭**，任何后续 session 重新「发现」它们时，答案是本文件的
`closed` 记录而非重新实作：

1. **FC-D2** Episode `labile_until` 冗余栏位——Window 物件承载已是单一事实。
2. **FC-D3** RL 淘汰／PPO 检索校准——FMA 引用的 MEMTIER 实验自身否定；
   `ShadowRlPolicy` 影子记录已覆盖可审计性。
3. **FC-D4** NDCG 自动权准——无标注环境下的过拟合风险（量测域 ≠ 产品域教训）。
4. **KV Cache Q4 分页**——host/推理引擎职责，非记忆域分层。
5. **Kuzu 嵌入式图库**——graph-engine＋neo4j adapter 已等价替代。
6. **lingua-py 原样引入**——Python 执行期依赖违反 100% Rust 原则；
   已由 `detect_language`（provenance 三态）替代。
