# B1 M1 local source 完整身份与 mapper 关闭事实

范围：B1 2.3 的原 source/mapper 身份前置。B1 2.2/2.3/2.5 与完整 M1 保持开放。
固定基线：`64fdcf582e0040de3053afae3bfbc2591459cae4`。

## 从原 authenticated parent 到局部 mapping

`M1LocalSourceIdentity` 表达 source 规格 §4 的九元组：boot attempt、physical slot generation、source lease epoch、outer source digest、SYSTEM/normal kind、logical workspace ID、local offset、local bytes、local digest。它是 authority-free 数据：parser 投影 canonical bounds、workspace 和 digests；调用者提供的 attempt/slot/epoch 本身不能授予 authenticity、loan 或 closure authority。

原 `M1BootSourceBufferSeal::local_aperture_backings` 从已 durably committed 的 selected attempt/slot generation 和原 sealed reservation epoch 派生身份。原 reservation factory 继续核 sealed authority、原 FrameLedger lease、同 parent pointer/length 和两侧 exact bounds，将每侧完整身份嵌入原 opaque `BootSourceApertureBacking`。没有新增 source owner，父 backing 与 quiesce receipt 仍由同一 M1 parent 持有。

原 `PreparedBootPrivateSourceClose` 捕获完整 source capability、physical `WorkspaceResourceIdentity` 和实际 HGATP root。commit 在首个 PTE store 前核这三项，再重新检查所有 live PTE；合法 commit 清本地 source L1/L0 分支后沿原 fence，保留 control/resident。原 `BootPrivateSourceApertureClosed` 保留同一组事实，不能授予 parent release。logical manifest workspace ID 与 physical workspace generation 是两种身份；本片携带两者，尚未实现批准的 native logical→physical/VMID route。

当前 v1 `BootPrivatePresentation::new` 明确拒绝 M1-tagged mapping。原 M1Sealed owner 的 v1 presentation、aperture、materialization 与 whole-parent closure 也仍拒绝。局部 mapper fact 不能经旧单 source handoff 导致整父 backing 被释放。

## 固定输入验证

|验证（完整 argv/env 在归档 logs/*.json）|结果|
|---|---|
|stable locked offline 原模块 host，c4-memory-import|143 passed / 0 failed / 0 ignored|
|同一 host harness 默认配置|129 passed / 0 failed / 0 ignored|
|shared machine-generation 的 m1_boot_source 原测试|2 passed / 0 failed / 0 ignored；307 filtered out|
|真实 HiveBase RV64 formal-boot+c4-memory-import release 库|RC0|
|真实 HiveBase RV64 默认配置 check|RC0|

三项测试合计 274 executions / 146 distinct names；host 两配置 union 为144，重复执行不计作独立 case。原始测试名、全部日志和五份 final controls 已保留。本片无失败 Cargo 命令；first enabled143 通过后只澄清源码注释，五项 final 均对固定 final-test-input-fingerprints 执行。

shared 新测试刻意使用 byte-identical 两 bundle，证明相同 local bytes/digest 与 parent context 不能替代 VM/workspace/bounds，核 exact source slice 与非零 attempt/slot/epoch。原 reservation 测试核每侧身份与同 parent 的 canonical projection 全等、零 context 拒绝、原整 parent capability 无局部身份；既有 authority、实际 bytes/zero tail、repeat/Drop quarantine 检查继续执行。

新 mapper 测试使用真实 aligned host 表、synthetic HPAs。foreign 两侧预检互换，以及保留 HPA/length/parent epoch/local digest 仅替换 semantic tag、分别替换 physical workspace/root，都在首个 PTE store 前 fail-stop；两侧所有 root/L1/L0 字节无变化。合法 SYSTEM close 保留 NORMAL 全表，逐项核 closed identity/workspace/root；NORMAL 再合法关闭。control/resident 保留；M1-tagged mapping 不能发布 v1 handoff。

独立临时集成用例沿原 scripted commit/reader、signed synthetic9/4 source 与 approved synthetic kernel pair、实际 aligned host parent/FrameLedger、原 M1 seal wrapper 和 retain 路径，逐字段核 committed attempt/slot/source epoch→local backing 身份，并回读 retain 后相同 capability。只读代码审查 0 confirmed findings；其初次未见临时 wrapper 集成的证据缺口，补读上述保留 harness 后已撤销，没有额外测试或产品改动。

## 开放的生命周期门

copyable backing 是带完整身份的 placement fact，尚无唯一 Unused→Borrowed→typed Closed 协议。mapper closed fact 只证明该局部映射撤销/fence；本地成功仍须 exact kernel resident operation/root-set 与 Bound→Frozen 联合提交，失败仍须 exact rollback/zero root-set 与 Failed 联合提交。它不能充当这些 terminal，不能 scrub/release parent。normal unused-abort、两个合法 outcomes 后的 parent close、reader/DMA/device cutover 和幂等回读仍须沿原 owner 实现。

host hfence 为 no-op；设备与 quiesce 是 scripted facts，kernel record 是 host shape stubs。真实 native owner仅交叉编译。本片不证明硬件 DMA/TLB、实际双 kernel ELF、M1 native private handoff/guest、完整 machine producer 或资源 freeze；不会把带身份的 mapper 测试计作上述验收。

## 可回读归档

[固定源码、输入与原始日志](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-identity.tar.xz)：1030340B，SHA-256 `cdd12602e0badb9af6f30a3085ec57dcb81b9b39d7b1360b48919a4db4942536`。
295 members / 294 payload files / 7337941B payload；全部成员与保留本地 bytes 全等，逐文件 manifest hash 全等。
136 repository inputs / 4813597B、107 raw depfiles、302 external hash-only、3 retained generated、missing0；4个 standalone src/lib.rs cwd joins 显式解析。最终 product Git blobs 必须逐项 join 全部136个 repository inputs。

归档包含 baseline/final source、authority/progress 快照、临时 Cargo package、controls、完整测试名、raw depfiles、工具链与 binary hash-only facts、diff、边界及只读 review 说明；未保留 Cargo target 或完整外部 registry。
