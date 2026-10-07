# M1 NORMAL kernel 的 SYSTEM device aperture 消费后续项

记录父 `6ba1f5488d16cfc0669f826fc26d9a06c98bf7d2`。独立 review 发现 P2 输入消费合同问题，本记录只新增 2.3.6，保持已冻结 E15/2.3.5 交付范围。

## 静态确认

原 M1 source v2.0 允许两 VM 的 GPA windows 重叠，device aperture 只约束 SYSTEM。`MachineGenerationManifest::new_m1` 及原检查保持这一合同。原 Native prepare/formal-m1 入口已有接入。

`crates/hivebase/src/boot_kernel.rs` 的 `qemu_virt_m1_local_boot` 按 authenticated local identity 选择 workspace、VMID、kernel approval 和 placement，却给两侧同一 SYSTEM aperture。`derive_gstage_table_plan` 对两侧都拒绝该 device root branch，并计两页 device tables；后续 G-stage verifier、prepared device target/finalize 和 `BootPrivateLocalHandoff::publish` 也消费同一设备 owner/authority。因此须沿完整准备、backing、handoff 和发布生命周期表达 SYSTEM 专属设备分支，不能仅跳过早期冲突门。

## 有限反例与边界

合法独立 NORMAL windows：image `[0x10000000,0x18000000)`、stack `[0x18000000,0x20000000)`、VS tables `[0x20800000,0x30000000)`。它们不碰 private source/control 或 SYSTEM 实际 aperture `[0x20000000,0x20200000)`，但全部位于同一1GiB root branch 0。SYSTEM 原 windows 位于 branch 1。对装得下的已批准非空 NORMAL plan，原 placement 的合法选择均在 branch 0，当前消费据源码确定拒绝为 `PageTableConflict`。

这是规格、源码与地址算术的结论，尚未执行完整 Manifest 构造、Native materialization 或 guest；未确认正式 boot 已触发，未证明设备访问越权。额外两页是源码资源下界，不是测得耗尽。

## 独立验收

沿原 checked Manifest/authenticated source/kernel preparation 保留上述同输入旧拒绝与修复后接受控制；SYSTEM device root 冲突仍拒绝，private source/control 冲突、source/approval 身份错配和两侧 HPA/backing 排他仍拒绝，原 single-kernel 控制保留。

仅 SYSTEM 保留设备分支、两页计账、device target 和 publication owner；NORMAL 保留自己的 private source/control、fence 与 terminal 合同。不新增 quota/registry，不通过收紧 Manifest 要求 NORMAL 避开 SYSTEM aperture。完整 dual-VM producer/source、整代物理 freeze、ordinary launch、guest/login/shell/apps继续开放。

独立原报告 `m1-normal-aperture-review-v1/root-aperture-review-v1.md`；proof JSON3376B SHA-256 `2a6b6e608325784c4c84adf4d6e7ee6b091330e3b0cf440fc0b0103979221f41`。7份 actual source/spec 的 mode/bytes/SHA 与 HEAD 一致且前后稳定；无新 Cargo/Rustc/产品执行。实现任务读取原 factory/derive/source合同核实，行为控制待本项实施。
