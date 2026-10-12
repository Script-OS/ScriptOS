# ordinary MM 完整输入与请求合同

## 范围

原 `2.1y.3a` 的联合实施合同已落实到 [design](../design.md#ordinary-mm-完整输入内存与请求登记)。当前 Native17、MemoryControl revision5、SystemMemory revision4、MM Entry v4 没有启用新语义。未来版本和最终 Shared/接口规格在同一条实现链路中推进；父任务、ordinary AS/lifetime、F1/F2 与 M1 未完成。

## 核定的边界

- assembler 保留同一次校验的完整 catalog、winner record、objects、provenance 和 source；MM 用独立 machine 输入跑完整 checker，按 revision 匹配两个 forest，不比较未传输的 projection。
- 原 Package AcquireSource 证明交付时的 current winner 和 held custody。MM 独立观察并读取实际 Source；code 已覆盖的 publication 复用，差集才取得 canonical eligible 普通对象 Source。当前实际两节点 fixture 不需要额外 provider2 Source。
- D122 已允许在 Ready 前完整物化 MM BootWired heap。复用 `mem::Heap`，所有 arena、metadata、padding 与实际 ELF/BSS 均进入原容量账；2MiB 不是运行峰值证明，checker 的 infallible allocation 仍需实际 fatal/D90 收尾。
- kernel Receive 成功的 Move 已归 MM。业务拒绝仍须收尾该实际引用；Reply/Invocation Close 只收调用和 Borrow。普通对象 Source 按对应 manifest/object bytes 校验，code subset 才进一步核 ELF/load plan。
- 原 creator key 在创建 AS 前预留；lost reply 查询原记录。Header 必须完整等值，重放不重新预约或刷新 end。物理取消后才关目标 Source 引用；每类费用沿自己的实际终态结算。
- 原 operation9 的 Acknowledge 只退休真实 PhysicalClosed 或 consumed NoCreator。MM 保留本操作终态和 caller replay；unknown、乱序 ACK、forgotten-ID barrier、共享 cache owner 和 generation 复用均有明确边界。

## 独立审查与验证

v320–v323 核查实际 production 接点、D122 heap、Source proof 范围，并提出 Move 拒绝、普通对象内容、projection 输入和退休/重放问题；原合同已逐项修正。v324 完整回读最终合同，有限接纳，不代签新 wire 或运行门。

最终 design：65759 B，SHA-256 `bfa641d77d9c8fce2d1f2b56716af8042a9958694921078637f57a5d0580bc2d`。

原始证据保留于 `target/evidence/`：

| 文件 | bytes | SHA-256 |
| --- | ---: | --- |
| `ordinary-mm-contract-registration-v1/before.json` | 114868 | `e6592758d3124c2fcac73137c3e7c3d6ad094ee19871c04e78954d0056a7a15d` |
| `root-f1-boot-issuer-joint-review-v322/ordinary-mm-contract-source-coverage-and-rejected-move-review.json` | 16224 | `4f40f43891ffa2370d6c6e67e30e86ea9c799a44a246dc3c47901900e3ab50c2` |
| `root-f1-boot-issuer-joint-review-v323/ordinary-mm-contract-corrections-creator-ack-and-header-replay-review.json` | 17115 | `463a67c06eea543fb572de18b15d35398d70ee2bff3d8ee40f21fe6e641b4478` |
| `root-f1-boot-issuer-joint-review-v324/final-contract-and-complete-input-retention-source-host-review.json` | 29421 | `9a52ebeec38a0df22d0965c973658f6b63d5f1eae99993a8b57d758f92797bc5` |

`openspec validate c5-native-application-launch --strict` 与 `git diff --check` 通过。本次提交只登记合同；collector 的生产输入保留由单独的同源 Host、Native 原预算、compiler layouts 和实际 Guest 验收，MM 联合接线继续开放。
