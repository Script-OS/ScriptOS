# Process 槽复用与撤销身份代际一致性

## Why

固定 0f69dd3 的源码审计发现：原 Process 撤销身份由 ObjectRef 经 RawHandle 编码（24 位 generation），但共享 arena 的 boot abort、三条 completion、ACK 和 allocator 以及正式 publication 投影仍按 u32::MAX 退役。最后可编码代际完成并 ACK 后，first-fit 能重复选择不可编码的下一代；普通 self staging 或非空 Commit 会拒绝该对象。

这是长期槽复用正确性债务。现已用原生产基线和相同测试模块复现四项功能红控制，并完成修复与 host/RV64 门；首次启动、登录和 guest 结果仍不由本项推断。独立审计见 [source evidence](evidence/20261007-source-audit.md)，执行范围见 [implementation evidence](evidence/20261007-process-generation-integrity.md)。

## What Changes

沿原 Process owner 统一有效代际上限，保留原撤销身份域，最后可编码代际进入 Retired。共同核对 boot/ordinary allocator、所有原 typed completion、pending ACK/tombstone 与 FormalProcessPublication 的实际投影，不新增 registry、marker、epoch 或另一份 completion。

## Capabilities

`skip_specs: true`：修复既有 Process 生命周期与 ABA 契约的机械一致性，不增加 ABI 或兼容分支。

## Impact

主要消费者为 lifecycle.rs、formal_runtime.rs 与原 completion/普通 Start fixture。本 change 单独处理，不混入 B3 peer source eligibility。Thread、AddressSpace、Invocation、Reply 的独立代际域保持按其真实消费者审计；LaunchAuthority/StartPermit 仍仅是后续候选。
