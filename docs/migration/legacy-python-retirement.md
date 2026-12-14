# Legacy Python Retirement

CI workflow `legacy-python-retirement.yml` 引用的退休狀態記錄。

## 退休對象

- 早期以 Python 實作的 prototype（`tau2_single_task.py`、
  `embedding_server.py` 等 `e:\memory` 根目錄腳本）僅作為上游語義的
  **參考實作**，**不是** UKMA 的交付物。
- UKMA 的正式交付物為 Rust workspace（30 crates、244 操作、53 封閉
  錯誤碼）；Python 腳本不構成任何 gate 的合格證據。

## 退休決定

- Python prototype 的行為語義（如 tau2 隔離槽、recall 精確任務身份、
  RAG 遞迴刪除）已於盤點中記錄為上游常量，並由 Rust 側的
  clean-room 設計移植承接（見 `docs/integration/` v2 盤點）。
- Python 源碼**不**被逐字移植（D6 C-a）；其 `legacy-python-retirement`
  gate 的合格條件是：**UKMA 對應功能由 Rust 實作並通過 Rust gate**，
  而非 Python 腳本可執行。

## 現況

- 狀態：`retired-as-reference`（作為語義參考，非交付物）。
- 阻擋條件：無（Python 腳本不參與任何 release gate）。
