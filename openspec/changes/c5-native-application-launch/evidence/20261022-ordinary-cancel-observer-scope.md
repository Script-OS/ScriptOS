# 旧 Source cancellation Guest 观察器与当前 ordinary descriptor

2026-10-22，使用已签 generation 60 产物运行 `verify-formal-m1-system-qemu.py --ordinary-source-cancel --timeout 1200`。九个 SYSTEM Ready 均返回 Success，随后观察器以 `ValueError: actual descriptor lacks same-frame Snapshot success` 停止，严格收据为 **FAIL**，无超时、`inputs_stable=true`。收据 SHA-256 为 `784efdac1bf579271b2d46e3926077d7e8732584cde9e22bd96f70621e95e022`；完整原件保留在 `/private/tmp/scriptos-m1-ordinary-source-cancel-20261022-v1/`。

已记录的第一笔 ordinary Start 调用有同帧 Snapshot Success：snapshot sequence 70 返回的 Buffer handle 与 Start sequence 71 的 descriptor handle 相同。后续观察器报错之前没有保存下一笔调用的请求字，因此此收据不能判定后续产品调用是否成功。

观察器 `ORDINARY_OBSERVER.observe_capability` 只追踪 assembler Snapshot 长度 `96/136/264`，漏掉现行 `shared::process_service::START_ORDINARY_DESCRIPTOR_BYTES = 200`。实际 `assembler_ordinary::invoke_start` 使用该常量编码并对 `descriptor_bytes.len()` 发出 Snapshot。因此该旧模式无法覆盖现行 ordinary Start 全链；其缺少 Snapshot 的报错是观察器证据缺口，不能当作产品 Source/IPC 失败。修正观察器需要同时更新其请求语义与 reducer 断言，再以新产物重跑，不能只放宽长度过滤后宣称通过。

本记录不改变产品代码、OpenSpec 完成状态或原 generation 60 的独立 SYSTEM9 PASS。M1 主链继续以当前 `--native-namespace-mainline --ordinary-completion-consume` 门及相关任务的实际 Guest 收据验收。

## 2026-10-22 generation 83 复核

使用已签 generation 83 原工件和测试密钥，同源 `source-caller-host` 九 root 夹具的五项当前正式内核 Host 测试通过：5 passed、0 failed、1641 filtered；完整日志 SHA-256 为 `87e8c2765bed43aab4f859272f7cdd34ca9a7e0325a7110f07c52a176b098d49`。这再次验证 post-Ready 合法 Invocation 与身份、Reply、keeper、grant 漂移拒绝，但沿用原夹具的 HS presentation 和 Source transport 边界，仍不签实际 Guest 全链。

原 `--ordinary-source-cancel` 严格 Guest 两次运行均为 **FAIL**，没有改观察器或产品：首次在八个 Ready 后进入 `ready_failed`，18 events、133.229 秒、无超时、输入稳定，收据 SHA-256 `650e105da56254851e314490c67837abfd1a50ea250c930eb4e32ae712f6eb8a`，原件 `/private/tmp/scriptos-m1-source-identity-generation83-20261022-guest/`；复跑九个 Ready 成功，首笔 ordinary Start 的原 Snapshot sequence 70 与 descriptor handle 相同，随后观察器报既有的 `actual descriptor lacks same-frame Snapshot success`，21 events、579.909 秒、无超时、输入稳定，收据 SHA-256 `6eefb1268da448ab3a200ab5949867579c94a1d3076daab9101fee8c2f7dd73a`，原件 `/private/tmp/scriptos-m1-source-identity-generation83-20261022-guest-v2/`。第一次失败没有 Source 操作，第二次到达的是 ordinary Start，均不能判定 Package `ACQUIRE_SOURCE` 的运行期身份门。

当前 ordinary Source cancellation reducer 的公开线序验收范围是 ordinary creator、取消、Query、ACK、Close；它不观察 Package `ACQUIRE_SOURCE` Reply/Invocation 身份、完整 Begin→Write→Seal→Move→Close→assembler retain。修订观察器时须按现行 200 字节描述符及当前请求合同整体更新，不能用这两份 FAIL 或仅调整 Snapshot 长度来关闭 Source caller 父项。`codex/completion-consume-handoff-20261020` 已是当前 `main` 的祖先（`06e1a08e`），本次复核未产生重复合并。
