# B1 kernel 构建依赖与实际工件批准审计

确认两处原 B1 规格缺口：完整 machine policy 纳入 exact kernel revision 后，不能继续编入该 kernel ELF；原 ELF revision 也不能单独证明运行时归一化 plan/image 的批准关系。已在原 B1、[D125](../../../../docs/decisions/D125-machine-generation-manifest.md#m1-两-kernel-的无环构建边界2026-10-05)及 [M1 source §1.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)固定无环分层和 topology v3 批准要求。没有新建平行项目，没有修改生产实现；B1 2.2/2.3 继续开放。

本轮固定 Git `53e1c6263efa6d2fc8f37c0f91cf34f02e95946c`，证据含 24 份该 tree 的输入和只读路径清单，见[输入与校验](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-kernel-build-graph-20261005/README.md)。这是静态架构与构建脚本审计，未编译、未运行产品测试。当前 C4 machine preimage 不含 kernel ELF revision，实际构建无环；下面的循环是把新 M1 批准直接接到旧完整 manifest 编译方式上的条件推论，不是已复现的 C4 故障。

## 按原 task 和 spec 核对

| 接点 | 原要求与实际事实 | 结论及原项目落点 |
|---|---|---|
| BG01 | B1 2.2；`kernel_elf.rs:199–231` 将 `BLAKE3(domain + stack_bytes + page_table_bytes + complete ELF)` 写入 plan revision。object index 不在 revision 输入中。 | revision 是最终 ELF 的输出，不能用手填 source revision、零值或 ELF 摘要排除区替代。 |
| BG02 | `formal-c3.rs:23–25,193–243` 编译机器源，直接取得 `manifest()`；完整 `manifest.policy_digest()` 是 `prepare_formal_bootstrap` 的 expected 值。`formal_bootstrap.rs:888–894` 在建立 bootstrap 页表前比较。 | 生产调用不是 `kernel_bootstrap_policy()` helper；只改 helper 不会解除实际依赖。`boot_generation.rs` 的另一机器源 include 是 test-only。 |
| BG03 | 当前 `machine_generation.rs:401–464` hash 包含 placement 等稳定输入，不含 kernel ELF revision。官方 `verify-formal-abi.sh:422–499,537–549,3020–3074` 顺序为根 ELF→checked profile→boot/kernel→kernel artifact→raw。 | 当前 C4 无自引用。Atlas 返回了旧行号/签名，最终依据固定 Git 源码；不以空 callers 声明无调用。 |
| BG04 | 新 M1 source §1 要完整 machine preimage 绑定 topology/两 revision；`boot_policy.rs:881–903` 的旧 topology v2 已将两 revision 入 hash。D125 又明确禁止 kernel digest 反向进入自身内嵌 policy。 | **确认规格组合缺口**：沿用旧入口会得到 `K = H(ELF(M))`、`M = H(topology(Ks, Kn, …))`。原 B1 2.2 先交付局部编译输入→ELF→revision→完整 manifest 的无环 DAG，2.3 同时迁移真实入口。 |
| BG05 | `kernel_elf.rs` 的 producer 只输出 plan/image；其模块明确 runtime 不解析 ELF。`elf_page_template.rs:119–241` 校验 ELF 并抽取 canonical load pages。HB 的 `boot_kernel.rs:232–268` 对 source 内 pair 重算 object digest、parse plan并校验关联。 | runtime 看不到 complete ELF。header revision 等于批准值与 bundle 内部 object 自一致，都不能独立证明 pair 是该批准 ELF 的产物；当前 HB 不承担新 M1 审批，不能把它当成已实现。 |
| BG06 | B1 2.2/2.3 必须比对实际两 kernel plan/bytes；现有 M1 值层只承载 revision。`boot_bundle.rs:36–42` 已有 kind/length/bytes object hash；`boot_kernel.rs:707–729` 的 kernel binding另含 bundle digest。 | **确认实际 pair 批准缺口**：同一个 workspace profile 纳入固定局部索引、plan/image 非零 object digest，topology 域推进 v3；host 由真实 ELF/参数核整组，HB 在物化前核实际 pair。复用已有 hash，无新增审批实体。 |
| BG07 | MIP04 要同 policy 的 A/B source；原 source §1 排除的是 sequence/local bundle/source digest，shared 注释排除含 bundle 的 kernel binding，没有直接禁止稳定 object digest。 | 本次不撤销 MIP04。相同 ELF/参数/固定本地 layout 确定同一 pair；只换序号改变 bundle/source/binding，稳定 policy 不变。更换已批准 ELF/layout 需新 machine generation。真实双序号用例仍待 B1；不是本轮已运行结果。 |
| BG08 | B1 2.3；D125、D132、D139 要唯一 provisioning source 和本地权威。旧 kernel 还用 manifest 的本地 root/grant/内存/placement输入。 | SoS 保留同一来源的受审阅局部批准输入，排除依赖自己或 peer ELF 的后继 digest。HB 批准完整代，私有 execution/handoff 绑定 machine/topology、VM/workspace、source/attempt/lease；SoS 复核本地事实并沿 receipt 保持完整 identity。单删旧比较或相信普通同值 payload 不闭合。 |

## 最小修订与后续门

修订原 D125 与 M1 source，补原 B1 implementation-plan/tasks 的前置与拒绝门。topology v3 的每侧 preimage 在 revision 后加入 plan index/digest、image index/digest，再保留 root digest/roles/raw roster；source/slot/control v2 字段布局不变。四 object/root 的固定局部 layout 给出 SYSTEM kernel indices 36/37、normal 16/17；这是本次规格约束，尚无这些真实 M1 artifact 的运行证据。

下一个 shared 切片应只落实同一画像内的 actual pair 批准、固定 layout 与 v3 hash 的正反校验。它仍不完成 B1 2.2/2.3。生产门还须证明：早期局部投影与后期完整 manifest 来自同一输入；错误 revision/ELF/pair 在物化前拒绝；跨 VM 的 local input/source/handoff 不可互换；同 policy 双序号成立；真实两 kernel 与各侧 root/seed 工件通过原页、槽、栈预算。旧十一根 producer 是否能形成正确 9/4 工件及 grants 继续逐项审查，不靠重排旧数组交付。

## 本轮验证范围

24 份输入逐项匹配固定 Git blob、mode、字节和 SHA-256。Luna 的独立只读清单用于路径交叉核对；Root 复读实际算法、入口、脚本顺序与权威规格。两 change 的 OpenSpec strict 和改动 diff 检查见证据；文档链接校验只覆盖本轮直接链接，未递归审计历史快照。

本轮没有 Cargo/RV64/正式 ABI 全门、签名、QEMU、重启、真实 source lease 或登录/shell/`/app`、`/deps` 运行结果；没有读取测试私钥。历史 SC01–SC21、MIP04 等报告保持其原输入和域，不能因为这份新规格变成 v3 或 M1 runtime 证据。
