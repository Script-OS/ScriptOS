# B1 局部 kernel 编译输入独立复核

接受固定提交 `3f21d0939a3cb8eec5158e57cd4457b295237568` 的编译前置交付：从已有本地 root 画像生成不依赖最终 kernel 身份的源码，再与后置 workspace 画像逐字节对账。Root 在固定 Git 输入上独立运行 source integration，5 项全部通过。**这只完成原 [B1 2.2](../../c5-normal-workspace-runtime/tasks.md) 的前置；2.2、2.3、2.5 及启动、登录、shell、`/app`、`/deps` 运行验收仍开放。**

本轮测试使用合成的 SYSTEM 九根和 normal 四根（9/4）画像，只做 host 投影与编译回读；未生成真实 root artifact/provenance、两个 kernel ELF、完整 machine manifest 或签名 source，也未执行私有 handoff 和 guest。已有实际工件门的历史证据保持各自范围。

## Task/spec 对照

| 合同 | 固定实现及独立检查 | 结论 |
|---|---|---|
| [D125 无环构建](../../../../docs/decisions/D125-machine-generation-manifest.md)与 [source §1.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入) | 生成 API 接收本 VM、epoch、roots、placement 与 stack/page-table 参数，不接收自身或 peer revision、完整 topology/machine digest；后置检查重新生成源码逐字节比较 | 接受局部数据机制，尚未交付同一 provisioning source 的真实工件关系 |
| 原 M1 root 结构检查 | `check_local_roots` 复用原构造器的九/四根、runtime memory、PM/MM/seed 依赖与设备检查；Root 从基线 `27476beb` 的 Git 字节核对，除移出最终三摘要非零检查及返回已有 roots 外，局部判定逐字相同 | 没有第二套 root policy；最终构造器仍调用该检查并拒绝三个零摘要 |
| root/grant/内存源码完整性 | 原 `emit_boot_service_set_profile_source` 及全部序列化 helper 与基线逐字相同；两侧合成输入的生成源码实际 host 编译、运行并回读完整 policy digest、VM/epoch、三个 window、stack/page-table 值 | 接受投影和回读；没有从合成画像推断 artifact/provenance 批准 |
| 固定局部 object layout 与尺寸 | image index 必须为 SYSTEM 37、normal 17；复用原 builder 的页对齐、非零与上界判定。Root 核对原 builder 除等价判定提取外逐字不变 | 接受数据检查；真实 ELF 的最小栈符号、映射数量和资源预算仍由实际 producer 检验 |
| [bootstrap ABI 双 guard](../../../../docs/interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md)及真实 placement | 原 ELF producer 的 stack relative offset、low/high guard 均为 4096；HiveBase 的 group span 计入 relative offset 与 high guard。最终生成门计算 `stack_bytes + 2 * PAGE`，与该几何合同一致 | 关闭本轮提交前发现的 guard 容量遗漏；两个 VM 的 exact-fit 与越界用例通过 |
| 后置对账 | SYSTEM 合成画像覆盖 root/workspace/Ready/grant/依赖/内存、epoch、placement 和尺寸漂移及源码字节改变；跨 VM 拒绝。分别改变最终三个 kernel 摘要不改变早期源码 | 只证明本地数据相等与无环输入；真实 ELF revision/pair 批准仍需原工件门，不能以这里的相等代替 |
| B1 2.2/2.3/2.5 与 B2 | 当前提交未修改正式 SoS 入口、HiveBase 私有 handoff、完整 manifest、签名 source、运行时 grants 或 seed failure consumer | 保持原 task 开放，不增加重复 change，不签收双 VM guest |

## 提交前发现与修正

初版 emitter 只比较 stack bytes 与窗口宽度，遗漏两端 guard。128 KiB window 会接受 124/128 KiB stack，但原 HiveBase 物化分别需要 132/136 KiB，必然返回 placement 不足。Root 依据原 producer 和 materializer 将该缺口交回原 B1 2.2；实现方在未修 emitter 上运行新增用例，确实得到 RC101。错误过滤串导致的零例 RC0 另行保留，没有计作通过。

固定提交中，两 VM 均接受 120 KiB stack 加两页 guard 恰好占满 128 KiB，拒绝 124/128 KiB stack；无 guard 的 128 KiB page-table 仍接受，132 KiB 拒绝。加法位于原尺寸上界检查之后，输入已不超过 `MAX_BOOT_BUNDLE_BYTES`，不会以未受界限的 u64 值进入相加。此修正发生于未提交实现，不把它描述为固定提交仍存在的缺陷。

## 固定输入、实际执行与边界

Root 从该提交导出全部 643 项 Cargo/product/machine/target 文件，逐项核 Git blob、mode、bytes 与 SHA-256；测试前后再次核对，无 overlay。唯一新 Cargo 命令为 `cargo test -p packaging --test m1_local_kernel_source --locked --offline -- --nocapture`，RC0，5 passed、0 failed/ignored/filtered；日志、工具版本和输入清单见[Root 清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-local-kernel-source-20261006-manifest.json)与[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-local-kernel-source-20261006.tar.gz)。外部 registry/sysroot 没有逐字冻结。

SYSTEM 源码 32528 bytes，BLAKE3 文件指纹 `487ade6d1df57fa5c948c4e789cd8a1192b836e676d4707e1078ee7933ce9972`；normal 15230 bytes，指纹 `51a3b6ead58eecad48808521a115f721a610f01b6069b8741260b9fb58b6bb2f`，与实现方回读记录相同。这些是合成测试源码的文件指纹，不是新 runtime 摘要域或批准值。

[实现方固定证据](../../c5-normal-workspace-runtime/evidence/20261006-b1-local-kernel-source.md)及[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-local-kernel-source.tar.gz)保留原失败、修正前后执行与自有缓存清理。其 shared、packaging library 和 RV64 check 结果不记为 Root 本轮新增测试；RV64 check 也不等于两个实际 kernel ELF 已构建。

Root 在归档并逐成员读回后只删除本轮独占冻结源码和 Cargo target：281258722 file bytes，其中 Cargo target 259614079 bytes，分配 278036 KiB；未清理共享或实现方 target。没有运行完整正式门、签名、资源物化、QEMU 或重启。

下一项运行交付仍依赖原 B1 的真实九/四根 artifact 与 provenance、受审阅局部输入、两份 exact ELF 和后置完整 manifest，再闭合原 2.3 的 VM/workspace/source/attempt/lease 与私有回执；SYSTEM 服务链接 B2/F2/BP3，用户登录和应用链继续 B3/B4、Audit、VFS/Environment、激活与 Native launch。局部源码 helper 的验收不改变这些依赖。
