# B1 ELF 与双 bundle 对账入口独立审计

固定提交：`46f5ec8e13a00227cc0bafe58fbb3993a69157cf`。本次核对原 B1 2.2 的两个 host 切片，未确认新的实现缺陷；B1 2.2/2.3 保持开放。完整执行记录、固定输入与临时测试见[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-elf-bundle-reconciliation-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-elf-bundle-reconciliation-20261005-manifest.json)。

## 按合同逐项核对

| 原任务/合同 | 实现与核验结论 | 边界 |
| --- | --- | --- |
| B1 2.2：完整 ELF 与局部批准 pair | `build_approved_m1_kernel_elf_artifact` 从完整 ELF、stack/page-table 参数重建 pair；image index 来自 profile；同时核对 ELF revision、plan/image 的 kind/length/bytes 摘要。现有聚焦测试通过，包括加载段、非加载尾字节、两个内存参数与各批准摘要变化。 | 不接受自报 plan revision 代替重建；尚无真实双 kernel 构建。 |
| B1 2.2：同 topology 的两份 local bundle | 公开入口先重建 SYSTEM/normal 两份 kernel，再核对 9/4 roots、38/18 objects、36/37 与 16/17 索引、role/PM/ABI、依赖及所有对象。两侧使用不同 fixture ELF 的独立测试通过，互换 ELF 或重复一侧被拒绝。 | 只验证调用方提供的 topology，不取得 machine manifest 授权。 |
| B1 2.2：对象真实字节与批准摘要 | `BootBundleView::parse` 只检查结构，新增 validator 对每个对象重算摘要，并与批准值、TOC 记录比较；kernel 还比对重建的 exact bytes。181 组结构合法替换经公开入口全部拒绝。 | root 工件的语义、来源与实际初始 grants 仍须由生产链审查；fixture 使用单字节 root payload。 |
| B1 2.2：稳定 policy 与两次 source | 现有公开入口测试在相同 topology 下编码 sequence 7/8，并通过共享 parser，source digest 不同。 | host 合成 bundle，不是两次真实构建或 durable attempt 证据。 |
| B1 2.2：真实 producer/完整 manifest | 本提交无 production CLI 接线；receipt 和 tasks 正确保留未完成状态。 | 仍需同 provisioning source 派生局部输入、构建两侧 ELF、生成完整 manifest 与真实 9+4 bundle/source/raw。 |
| B1 2.3：HiveBase/SoS 接收与资源 | 本次未交付或执行相关 consumer；原任务继续开放。 | 私有 handoff、本地批准/全代关联、VM/workspace/source/attempt/lease、资源 owner/回执与失败边界仍须共同闭合。 |

对应依据：[B1 tasks](../../c5-normal-workspace-runtime/tasks.md)、[实施前置](../../c5-normal-workspace-runtime/implementation-plan.md)、[ELF slice receipt](../../c5-normal-workspace-runtime/evidence/20261005-b1-elf-approval-rebuild.md)、[双 bundle slice receipt](../../c5-normal-workspace-runtime/evidence/20261005-b1-source-reconciliation.md)。实际代码入口为 `crates/packaging/src/kernel_elf.rs:226` 和 `crates/packaging/src/m1_boot_source.rs:234`；对象核对位于后者 `:375`。Atlas 的本地 manifest 查询只返回一个已存 import，不能据此声称完整调用图；本次结论来自固定 Git 源码和执行。

## 独立执行

固定 Cargo.toml/Cargo.lock、全部 crates 与三个 machines 文件，共 638 个输入；逐项核对 Git blob/mode、长度与 SHA-256。编译在 Root 专属副本和 target 内执行，使用 `--locked --offline`；未修改主工作区或实现 agent 的产品源码。

1. 未加临时测试的固定输入：`m1_boot_source::tests::` 8/8；`kernel_elf::tests::m1_approval_rebuilds_exact_elf_pair_and_rejects_changes` 1/1。
2. 仅在副本既有 test module 内插入两个临时测试：2/2。所有产品字节保持原样，插入内容和基线分别记录。
3. 第一个临时测试逐侧改变全部 56 个对象 payload，分别保留旧 TOC digest、更新为新 payload 的自洽 digest；改变全部 13 个 root 的 role、ABI、三个同 kind 对象引用，再改变两侧依赖与 sequence。181 行均先通过原 bundle parser，再由公开批准入口拒绝。行数是一个测试内的语料数，不是 181 个 test function。
4. 第二个临时测试为 normal 生成不同的有效 fixture ELF，以独立 BLAKE3 preimage `domain + stack + page-table + whole ELF` 核对 revision，再按两侧各自批准值执行公开入口。正确组合接受，交换 ELF、两侧都传 SYSTEM ELF、两侧都传 normal ELF 均拒绝。

实现方报告的 packaging lib `138 passed / 7 ignored` 属于其执行证据；Root 本次只执行上述 11 个 test functions，没有重复完整 suite。Luna 只读核对代码 assertions、receipt 与 task 状态，没有代运行测试。

本次未执行真实双 VM kernel 构建、生产 manifest 生成、签名 raw、guest/QEMU、登录、shell 或 `/app`、`/deps` 应用运行；不得将 host 审计通过解释为这些功能已经完成。证据归档复读成功后清理本次专属 frozen/target，日志、清单与临时测试保留。
