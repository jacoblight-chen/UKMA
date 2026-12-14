# Upstream Baseline Report（MIG-01 鎖定 SHA）

本檔案是 MIG-01 gate「鎖定原始 CodeGraph SHA」的權威記錄。三個上游的
pin 在此鎖定，並與 `crates/code-intelligence/src/tristream.rs` 的
`upstream_commit` 欄位交叉一致（B2/C2 coverage gate 的三方一致之一方）。

## 上游清單與鎖定 SHA

| 上游 | 授權 | 角色 | 鎖定 commit | 來源 |
|------|------|------|-------------|------|
| `colbymchenry/codegraph` | MIT | Track B（code intelligence 設計移植） | `2571b3d11a82e945527ae2138d3f8ffa0cd89267` | tristream.rs `B2_SLICES.upstream_commit`（2026-12-12 實測） |
| `codegraph-ai` | AGPL-3.0（D-a） | Track A（Rust 引擎設計移植，27 Pro + 42 community，v0.21.2） | `ae4b2e54fc8ce1c074523943fc750b20f68bf8aa` | 本地 checkout HEAD（W-0.2 實測） |
| `volcengine/OpenViking` | AGPL-3.0（D6 C-a clean-room） | Track C（virtual-FS / 分層語境 / 編譯 設計移植） | `1ba89eaff71753cd426191c6e81bc3c2e20fd0b2` | tristream.rs `C2_SLICES.upstream_commit`（2026-12-12 實測） |

## Pin 對齊（W-0.2 reconciliation）

存在兩個 codegraph pin，本報告明確其關係與權威：

- **Slice pin（權威，migration 用）**：`2571b3d11a82e945527ae2138d3f8ffa0cd89267`
  - 由 `tristream.rs` 的 `B2_SLICES`／`C2_SLICES` 鎖定，是 ledger 與
    B2/C2 parity report 的三方一致基準。MIG-01 以此為「鎖定的原始
    CodeGraph SHA」。
- **Spec / CI baseline pin**：`590c2ca7dd7b37bd1d41caf45fac535b6522f969`
  - 由 `upstream-baseline.yml` CI workflow 引用（ubuntu-22.04、rust
    1.94.1），作為上游行為回歸的 baseline 參考，**不**是 migration
    ledger 的權威 pin。

**對齊決定**：P0 採用 **slice pin** 為 migration ledger 的權威 commit；
spec/CI pin 僅記錄為 CI baseline 參考。兩者差異在 ledger 中不得混用——
ledger `upstream.commit` 一律填 slice pin。OpenViking 的 slice pin
（`1ba89eaff…`）與 codegraph-ai 的 HEAD tag（`0.3.22`）各為其 track 的
唯一權威 pin，無第二 pin 需對齊。

## 與 ledger 的三方一致

- `docs/migration/ledger/tb2-*.yaml` 與 `tc2-*.yaml` 的
  `upstream.commit` 必須等於本報告鎖定的 slice pin。
- `docs/migration/b2-parity-report.yaml`／`c2-parity-report.yaml` 的
  `ported` 集合必須等於 `tristream.rs` 的 `B2_PORTED_SLICES`／
  `C2_PORTED_SLICES`。
- 三方任一不一致即為 MIG-01 FAIL（由 B2/C2 coverage gate 強制）。
