# 旧 Source cancellation Guest 观察器与当前 ordinary descriptor

2026-10-22，使用已签 generation 60 产物运行 `verify-formal-m1-system-qemu.py --ordinary-source-cancel --timeout 1200`。九个 SYSTEM Ready 均返回 Success，随后观察器以 `ValueError: actual descriptor lacks same-frame Snapshot success` 停止，严格收据为 **FAIL**，无超时、`inputs_stable=true`。收据 SHA-256 为 `784efdac1bf579271b2d46e3926077d7e8732584cde9e22bd96f70621e95e022`；完整原件保留在 `/private/tmp/scriptos-m1-ordinary-source-cancel-20261022-v1/`。

已记录的第一笔 ordinary Start 调用有同帧 Snapshot Success：snapshot sequence 70 返回的 Buffer handle 与 Start sequence 71 的 descriptor handle 相同。后续观察器报错之前没有保存下一笔调用的请求字，因此此收据不能判定后续产品调用是否成功。

观察器 `ORDINARY_OBSERVER.observe_capability` 只追踪 assembler Snapshot 长度 `96/136/264`，漏掉现行 `shared::process_service::START_ORDINARY_DESCRIPTOR_BYTES = 200`。实际 `assembler_ordinary::invoke_start` 使用该常量编码并对 `descriptor_bytes.len()` 发出 Snapshot。因此该旧模式无法覆盖现行 ordinary Start 全链；其缺少 Snapshot 的报错是观察器证据缺口，不能当作产品 Source/IPC 失败。修正观察器需要同时更新其请求语义与 reducer 断言，再以新产物重跑，不能只放宽长度过滤后宣称通过。

本记录不改变产品代码、OpenSpec 完成状态或原 generation 60 的独立 SYSTEM9 PASS。M1 主链继续以当前 `--native-namespace-mainline --ordinary-completion-consume` 门及相关任务的实际 Guest 收据验收。
