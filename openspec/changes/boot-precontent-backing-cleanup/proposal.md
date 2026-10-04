# Boot 内容提交前 backing 的正式清理入口

## Why

启动物化先取得全部 semantic backing，再逐页提交内容。`BootRootMaterializer::abort_prepublication` 对 `Materializing/VmBoundMaterializing` 页调用现有 `BootResidentGateway::scrub_backing`，此时 adapter 的 backing 可能尚处于 `BackingLive`。当前 trait 实现固定选择 `Scrub`，而其 release preflight 只接受 `ContentLive`，直接返回 `WrongState`，没有发出允许关闭该 backing 的 `AbortAcquire`。

[startup §2.18.5](../../../docs/architecture/execution/startup-and-exit.md)要求失败逆序归还所有真实 reservation/backing，并产生 exact rollback receipt；[resident wire 合同](../../../docs/interfaces/kernel-abi/boot-resident-gateway-v1.1.md)已有 `BackingLive -> AbortAcquire` 与 `ContentLive -> Scrub` 两条明确边。本断点使部分 Acquire 失败或内容提交前失败的恢复清理无法闭合；production coordinator 对该 `WrongState` 进入 fatal，不能形成 source rollback closure。owner 仍被保留，不能据此宣称 PTE 泄漏、用户可达隔离突破或正常 C4 启动失败。

已有 `cleanup_translation_uses_abort_before_content_and_scrub_after_content` 测试直接调用较低层 release helper；另一项 rejection 测试仍持有 backing receipt，调用 `abort_acquired_backing`。两者没有经过 materializer 实际使用的 trait 入口。逐项源码对账、限定观察实验和证据边界见[审计报告](../poc-to-target-cutover/reviews/20261003-boot-resident.md)。

## What Changes

MM handoff 后续审计又确认同一入口影响 transport 的内容前失败：`close_import_window_before_layout_seal` 对 building tail 的 Materializing/VmBoundMaterializing 调同一 `scrub_backing`；只有 receipt 尚未移入 resident 的 rejected-backing 分支使用正确的 typed AbortAcquire。该扩展来自实际调用链静态核对，未新增完整 transport failure 运行观察，沿同一 P1 修复，不另建 owner 或 change。见 [MM handoff 审计](../poc-to-target-cutover/reviews/20261003-mm-handoff.md)。

复用原 adapter 的 correlation record 和两种既有 wire operation，使 materializer 的内容提交前清理经正式 trait 入口关闭 exact backing。仅确认真实清零/关闭后返回既有 typed completion；保留同 request 的 uncertain retry、terminal replay、代际和 cross-kind 拒绝。补充经过该入口和原 materializer 清理 seam 的定向失败语料。

本 change 已在原 gateway adapter 的 journaled cleanup 入口实施并完成定向 host 验证。`BackingLive` 走既有 `AbortAcquire`，`ContentLive` 仍走 `Scrub`；结果与证据边界见[实施记录](evidence/results.md)。wire、authority 正文和 C5 apply 未改变。

## Capabilities

`skip_specs: true`；恢复既有架构不变量，不新增 capability、状态、receipt、第二份 page owner 或协议兼容路径。

## Impact

拟修改 `crates/sos-kernel/src/boot_resident_gateway.rs` 的 cleanup 选择及其测试，必要时在原 `boot_materializer`/`boot_runtime` 测试 seam 增加联合回收断言。不扩张普通运行期/DMA/MM Ready 收尾，不重复 VM table topology、StartStack 或 D131/C5 决策项。实际 guest 故障注入和签名 raw 重验仍须沿原 test generation/harness，host 结果不能代签硬件 closure。
