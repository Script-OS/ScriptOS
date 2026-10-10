# B1 4KiB source mapper 与原页表 owner 前置

范围：原 B1 2.3 的 source aperture 映射前置。完整 M1 与 B1 2.2/2.3/2.5 保持开放。
代码基线 product `6f8102dfedf05503272be66714c06f70ff959be6`；发布父提交为独立审计 `1ea2b2e25a2e24d26f84c8a934b85b9503da3d8b`。

## 原 owner 的改动

- 原 `BootPrivateApertureMap` 的 source 统一使用4KiB readonly L0叶，接受4KiB对齐的HPA与window；control/resident保留原2MiB叶。固定source GPA为2MiB对齐、窗口上限64MiB，因此最多32个下级表，不随HPA偏移增加表数。
- 原 `BootWorkspaceGStageTables` 增加对连续32个source L0页的move-only发布权限，unsafe构造检查root/private L1/source L0对齐、完整物理范围及彼此不重叠。prepare还核这三种table span与source/control/resident backing互不重叠、private branch与全部16384个下级项为空，不发布PTE。
- commit填确切source page的readonly叶、只链接所需L0页，最后沿原release fence发布root并执行原hfence。live预检检查全部active/unused L1和L0项；source close先完成全量预检，再清source L1/L0并fence，control/resident和root保留。Drop先撤root/fence，再清所有L1/L0并释放resident。
- 原native kernel G-stage plan在private L1之后计入32个L0页，原backing逐页核连续性、原verify核空表；`PreparedKernelExecution`通过原take方法交出这些发布权限，原G-stage digest覆盖新增页。页表页数从最坏143变为175，即32页/131072B增量；仍在原1个2MiB extent的512页内，原extent ceiling在物理分配前生效。这里没有增加第二物理extent，也没有完成整机资源freeze。

## 固定输入验证

|命令（完整argv/env在archive logs/*.json）|结果|
|---|---|
|stable cargo test --offline --locked --lib --manifest-path aperture-host/Cargo.toml --features c4-memory-import -- --test-threads=1|141 passed / 0 failed / 0 ignored|
|同一原模块host harness默认feature|127 passed / 0 failed / 0 ignored|
|stable cargo build --offline --locked -p hivebase --lib --release --target riscv64gc-unknown-none-elf --features formal-boot,c4-memory-import|RC0|
|stable cargo check --offline --locked -p hivebase --lib --target riscv64gc-unknown-none-elf|RC0|

两配置合计268 executions / 142 distinct test names，共同用例不重复计数；名字及control在`test-name-index.json`。原private aperture现有10个用例随页表结构调整，新增3个用例：1/511/512/513/16384页映射逐PTE解码、首尾相邻页不进入窗口及全部lower清零；lower表与root/L1/backing别名、对齐/物理上界拒绝且无发布；active/unused lower损坏使全量预检拒绝且不部分撤销，修复后正常close，closed orphan项仍拒绝。新增用例不读取实际M1 parent字节。

## 证据边界与后续

临时harness以原path编译boot_private_handoff、boot-store、block、reservation、FrameLedger/frames、platform/workspace memory。PTE数组为实际owned aligned host memory；HPA和本地长度为cfg(test) capability。host hfence为no-op，不证明hardware TLB、远程hart fence或guest。三个boot_kernel record是host shape stubs；原native allocator/prepare/finalize/entry仅由完整RV64库编译验证，未在host执行。device/read/quiesce继续为scripted adapters。

生产source capability仍由整份reservation导出。M1 SYSTEM起点4096，normal起点4KiB对齐；当前改动仅使mapper可表达其将来的确切窗口，尚未从authenticated parent派生固定两侧capability，未mint两侧local loan。因此本片不能声称实际M1 header/peer隔离、private handoff成功、本地typed terminal、parent合法关闭或运行链已切换。两側local身份/borrow、success/rollback/fence联合提交、Unused normal abort、双terminal后原parent释放、retained-parent设备gate、raw-boot M1入口、实际双kernel/完整producer、资源freeze与guest继续由原B1完成。

初始临时包重命名的locked检查RC101保留，下一次offline只更新临时包名lock后通过；后续最终两配置均locked。早期138用例日志是过程记录，最终depfile closure对应增加3个用例后的固定源码；不以早期日志为最终验证。

## 可回读归档

[固定输入与原始日志](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-aperture.tar.xz)：1021424B，SHA-256 `1be7bb4e770e5d15e6c3412d53ff7c4cd868391f801e4807c4d921d84408af5c`。
269 members / 268 payload files / 7113292B payload；成员字节与本地逐项全等，manifest逐文件hash全等。
132 repository inputs / 90 raw depfiles / 251 external hash-only / 3 retained generated / missing0。standalone src/lib.rs的cwd以及/private/tmp路径由显式depfile join解析。132 repository输入需与最终product Git blobs逐项join。归档保留两份baseline源码、final源码/输入、authority/progress、临时Cargo package、全部control/logs及hash-only binary facts，不保留Cargo target或完整外部registry。
