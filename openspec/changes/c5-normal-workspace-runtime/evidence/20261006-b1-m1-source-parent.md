# B1 M1 source 读取、kernel pair 与父 source 封存前置

范围：原 B1 2.3 的保护启动来源前置。完整 M1 与 B1 2.2/2.3/2.5 尚未完成。
基线：`5f0b22b16216d22a1eb2bd06527530e748e50a6c`；前片 product `91ce762e`。

## 同一 owner 的改动

- 同一完整 Manifest 投影两侧 kernel revision、canonical plan/image 索引及批准 digest；M1 source 的 topology/workspace/slot 容量继续来自同一 policy。SYSTEM9 的 pair 是36/37，NORMAL4 是16/17。
- 原 allocation capability 新增私有固定 ceiling：v1 为 `MAX_BOOT_BUNDLE_BYTES`，M1 为 `MAX_M1_BOOT_SOURCE_BYTES`。原 reservation 仅接受这两种 ceiling，先验证 visible length 后按真实2MiB frame rounding申请原 FrameLedger；未提高单 bundle 格式上限。
- 原读取 journal、4096B scratch、bounce copy/retire路径共用 checked geometry。v1/M1 payload ticket 均绑定具体 source reservation epoch；M1入口再绑定 authority 当前 durable InFlight、完整 admitted policy/resource、原 WRITE/FLUSH 的 queue epoch。Prepared phase是读取和seal的前置；失败发生在source可写访问之前，成功只复制签名payload prefix。
- 签名、canonical envelope与两个bundle摘要通过后，额外核两侧实际 kernel plan/image bytes 的批准digest、revision、唯一canonical对象位置和image mapping。原reservation在private bytes验证之后seal，move-only M1 parent同时保留物理source与精确quiesce receipt。
- 父source移入原 `BootSourceLeaseAuthority` 的M1状态。旧v1 presentation/lease/materialization/whole-parent closure拒绝该状态；尚未mint任何M1 local loan或释放父source。无合法闭包时，原sealed Drop保持quarantine，不能回到free pool。

## 固定输入复验

|命令（完整argv/env见archive的logs/*.json）|结果|
|---|---|
|stable cargo test --offline --locked --lib --manifest-path source-host/Cargo.toml --features c4-memory-import -- --test-threads=1|128 passed / 0 failed / 0 ignored|
|同一host harness默认feature、--test-threads=1|114 passed / 0 failed / 0 ignored|
|stable cargo build --offline --locked -p hivebase --lib --release --target riscv64gc-unknown-none-elf --features formal-boot,c4-memory-import|RC0|
|stable cargo check --offline --locked -p hivebase --lib --target riscv64gc-unknown-none-elf|RC0|

两配置合计242 executions、129 distinct test names；共同用例不能重复计为独立case。host直接以原path编译boot_store/boot_block/boot_reservation/FrameLedger/frames/platform/workspace_memory，生产库构建使用原crate。所有全局owner用例串行。

新增测试：两侧16个canonical、重新计算digest并重新签名的source拒绝语料；9/4对象namespace与pair替换拒绝；两个原reservation测试核真实host aligned backing、原ledger、超过64MiB的固定M1容量token、exact visible/whole extent rounding/scrub、seal只读、closure预检与sealed Drop quarantine。脚手架一个集成执行原reserve→WRITE/FLUSH commit→read→copy/retire→seal→retain，核旧epoch ticket、wrong queue、5类read失败、末块unsigned tail不复制、错误resource/queue回执保留原owner、v1 APIs拒绝以及Drop不提前free。

## 证据边界

`source-host/src/lib.rs` 是临时脚手架：hart identity、HS-Bare、legacy layout/console为host事实，设备completion/read disk/quiesce为scripted adapter事实。source、FrameLedger/frames、reservation、boot-store的实现为原仓库模块，物理内存是host owned aligned allocation。它证明这些代码的字节和owner转换，未证明真实disk durability、设备reset/interrupt/DMA closure、guest或private mapper fence。

kernel plan/image是有效但合成的映射字节；其余根对象是model bytes。16个负向case的外层签名和canonical摘要先通过，再在实际kernel批准/plan-image校验处拒绝。这里不声称真实M1 kernel ELF、完整root语义/provenance/native consumer或唯一machine provisioning。

容量大于64MiB的reservation用例使用仅cfg(test)的opaque allocation constructor；production capability只能从本格式的authenticated prepared attempt产生。该用例不代表已生产超64MiB的实际approved envelope。初始host recipe的非test构建失败与集成helper lifetime错误保留在failure-notes/logs/first harness中；早期日志用于过程记录，最终raw depfile closure只对应固定最终输入。

## 剩余原 B1 工作

两侧Unused→Borrowed→Closed local loan、typed success/rollback与VM terminal/fence、父source合法关闭、retained parent下的bootstrap device→formal driver gate、private handoff、raw-boot M1入口、实际双kernel/完整producer、资源freeze、seed failure/Ready/guest都保持开放。当前M1 parent持有quiesce receipt，尚未调用旧whole-source-closed device gate。

## 可回读归档

[全部固定输入与日志](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-parent.tar.xz)：1029740B，SHA-256 `8fab9905ee29dcafeffd03981edf82ba29d4c5a574ebeb4f369bd22420547957`。
292 members / 291 payload files / 7340724B payload；每成员与本地字节全等，manifest逐文件hash全等。
`input-index.json`记录132个repository输入、91个raw depfile、251个external hash-only输入、3个保留generated输入，missing=0；132个repository输入必须与最终product Git blobs逐项join。外部registry/toolchain文件仅hash，无完整vendoring。`depfile-source-resolution.json`明确standalone src/lib.rs cwd与/private/tmp解析。归档不包含Cargo target；其hash-only binary facts与final cargo日志可核。
