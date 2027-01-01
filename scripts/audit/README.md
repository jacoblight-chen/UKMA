# `scripts/audit/` — 靜態盤點腳本（唯讀）

對應 `docs/UKMA_L0-L5_Optimization_Plan.md` 的 **OP-00**：把 2026-12-31 L0–L5 重新盤點用到的量測腳本固化進版控。
每支腳本都**只讀檔案、不寫檔、不改 runtime**（`.github/copilot-instructions.md`：Python 不得實作生產路徑）。

所有腳本以自身位置推導 repo 根目錄（`ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))`），
所以可在任何 clone 的任何工作目錄執行。

| 腳本                     | 產出                                                                                                       | 方法與**已知限制**                                                                                                                                      |
| ------------------------ | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `layer_graph.py`         | 分層矩陣、逆行邊分類（`dev-only`／`port-inversion`／`VIOLATIONS`）                                         | 讀每個 `Cargo.toml` 的 `name` 與 `*dependencies` 區段。層級表寫在腳本內，需與 `docs/UKMA_v0.2.0_Full_Spec.md` §2.1 同步（OP-B2 會改 3 個 crate 的層級） |
| `lock_poison.py`         | 正式碼的 `.lock().unwrap()/expect()` 站點（檔＋行號）                                                      | 只找**單行**形式；`match m.lock() {}` 或跨行的取鎖不會被找到。已切掉 `#[cfg(test)]` 之後的內容                                                          |
| `risk_scan.py`           | 每 crate 行數與風險標記（`todo!`／`unreachable!`／`unwrap`／`expect`／`unsafe`／`allow(dead_code)`）       | 以檔案內**第一個** `#[cfg(test)]` 為切點（同檔多個 test module 只切最後一段會高估）                                                                     |
| `l1_ports2.py`           | adapter × port 實作矩陣                                                                                    | 正則 `impl … <Trait> for`；候選 trait 限 storage-ports／graph-engine／4 個網域／traceability                                                            |
| `port_impl_crates.py`    | 零實作／只有測試替身的 port trait                                                                          | 同名別名實作可能被計入                                                                                                                                  |
| `dead_public.py`         | L2／L3 零引用的 `pub fn`                                                                                   | 全 repo 詞頻 ≤ 1；同名字串出現在註解也會被當成「有引用」（低估死碼）                                                                                    |
| `l0_checks.py`           | fixture／錯誤碼／`tests:` id 的覆蓋                                                                        | 只比對字串                                                                                                                                              |
| `op_coverage.py`         | registry 與 handler 原始碼的字串覆蓋                                                                       | **不是**「handler 有註冊」的證據；真正的覆蓋看 `crates/ukma-mcp/src/handlers/mod.rs` 的 `every_registered_operation_has_a_handler`                      |
| `find_callers.py <符號>` | 指定符號在正式碼的呼叫點                                                                                   | 只搜 Rust；切掉 `#[cfg(test)]`                                                                                                                          |
| `lang_coverage.py`       | 多語盤點五張表：T1 語言符號呼叫點／T2 wire 語言欄位／T3 analyzer 宣告×實際 tokenizer／T4 語言設定／T5 摘要 | 對應 `docs/UKMA_L0-L5_Multilingual_Plan.md` ML-00；T2 的「讀取點」是名稱启发式（有無引用），不是語意分析；T3 的實際 tokenizer 對照是腳本內人工維護表    |

重跑範例（PowerShell）：

```powershell
python scripts\audit\lock_poison.py
python scripts\audit\layer_graph.py 2>&1 | Out-File -Encoding utf8 target\audit\layer_graph.log
python scripts\audit\find_callers.py assert_ready
```
