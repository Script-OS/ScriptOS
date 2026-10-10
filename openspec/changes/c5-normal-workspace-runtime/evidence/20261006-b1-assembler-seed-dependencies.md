# B1 Assembler seed 的 Package/raw 准备依赖

## 范围

本片落实原 B1 2.2/2.3 的 Assembler preparation 迁移：按 [D139 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)，seed 准备输入依赖 Package/raw，不执行 Identity `DescribeRecovery`。原[审计](../../poc-to-target-cutover/reviews/20261005-b1-v3-and-assembler-review.md)指出该返回值被丢弃，旧 pre-Ready 调用构成普通 Identity 服务的错误启动前置。

固定产品输入基于 `c1eeab98cc3a85d32e70d0b3f6db7f000bbe600b`；源文件冻结时 HEAD 为 docs-only 的 `3edd9b6a3b120e34bc5896c82477b1af6552828d`。既有 reviewer 已只读核对本片合同及失败边界。**B1 2.2/2.3/2.5 保持开放**：实际九/四根 producer、九 raw grants、两个 kernel adapter/私有 handoff、seed failure、普通 LaunchAuthority/PM/Identity admission consumer 及 F1/F2 均未由本片交付。

## 实现闭环

- 初始合同硬切为 grant revision 7、Ready domain v7。五个 handle 的 slot 为 self=0、clock=1、Package=2、raw=3、MM=4；Ready preimage 绑定角色 `[11,8,6]`、全部实际 handle/interface/rights/operations 和两个 bulk profiles。
- catalog 保留两页 Ordinary owner window，raw 保留一页；profile key 为 1/2。machine intent、artifact producer、真实 ELF marker、linker PHDR、mapping 检查、MM Acquire 及 kernel route 同步移除 Identity。Assembler StartAfter 为 Package/raw；Credential 的 Identity client 保留原语义。
- `assembler_identity` 及其孤立测试删除。准备链先核 raw session 和 Head，再验证当前 Package receipt、完整 catalog/forest 和 exact revisions，最后编码并以原 exact Head ID/sequence 持久化。独立 CatalogBinding/store ID、旧 record 失效判定、ObjectPut/RefCAS、未知结果停止规则均沿原 owner。
- MM 两次 Acquire 使用请求 ID 1/2，临时 NativeHeap 后续请求从 3 开始。目的缓冲仍由 MM 分配；成功返回后 dealloc、decommit、release 并确认 heap 释放，再提交 Ready。没有新增持久对象或准备格式，`BootstrapPreparationRecord v1` 字节合同不变。
- 原只读 consumer observer 按实际 Assembler ELF 的新 Rust ABI 读取 destination `$a6`，在原返回点、释放 heap 之前只读 bounded preparation；不读取 Identity/provider 窗口。结果 schema 硬切 v2，不再宣称 Identity 恢复/用户事实。

## 验证

原命令、失败日志、输入字节、实际 ELF、生成器 stdout、逐字段差异、调用图和 guest 输出见[同名归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-assembler-seed-dependencies.tar.xz)。

| 门 | 实际结果 |
|---|---|
| 最终 shared `boot-handoff` 完整命令 | RC=0；library 273 passed，独立 Ready preimage 与 integration/doc tests 通过 |
| system-services 完整命令 | RC=0；library 266 passed |
| 最终原 `verify-formal-abi.sh` | 14 组 Rust 结果累计 3681 passed 执行、10 ignored、0 failed；实际 cross/profile/ELF/调用图/原栈预算通过，最终 RC=1 |
| SoS bootstrap / HS 栈 | 63632/65536、123568/131072 bytes |
| 当前 C4 runtime 51 个入口 | 最大 424784/507904 bytes；524288 stack 和 16384 reserve 不变 |
| 十一 native roots | 最大 Package 115552/131072；Assembler 28736/131072 bytes |
| 原债务门 | PID 808/800、裸 HPA/GPA 626/610；fixed_megapage 235/236，checker/baseline 不变 |
| 独立原 raw producer 与 kernel root semantics | RC=0；实际签名镜像语义测试 1 passed |
| 原 `verify-formal-c4-qemu.py --observe-preparation` | RC=0；十一根 Ready，mask=2047，原 verdict `ok=true` |

host 正反语料覆盖五 handles/两 profiles、独立 Ready canonical preimage、错误 slot/alias/page count、旧 revision 6/旧六 handles/替换为 Identity client。旧 grants 反例先重算 handle digest 并绑定新的 machine handle policy，仍以 `InvalidHandlePlan` 拒绝，不能靠过期摘要误挡。kernel 路由拒绝 Assembler Identity operation；prepare 第一个 provider operation 为 raw `DescribeSession`，无 Identity grant 即能走完整 prepare。现有 raw Head exact ID/sequence、Package observation/revision/forest、transferred window、MM Pending/terminal/Close 与未知结果停止语料保留。

首轮 shared 测试暴露旧 slot/aggregate pin，packaging 暴露旧三参数/fixture index；首轮原 formal 在旧 fixture 与 checked profile 门 RC=101。这些原日志全部保留。修正局部测试并从原脚本的实际 native/profile 生成段取得完整 stdout，随后重跑完整原 formal。摘取段保持原 toolchain/flags/argv；它本身不作为全 formal 成功证据。

最终 checked profile 为 139946 bytes，SHA-256 `dd41cdd80eebfb57fd565805230e857ace0dcf338720c26fd4e090962c9395ae`，逐字节复制生产 stdout。原 profile、全 diff 与十一根字段对照保全；ROOT0–9 的非工件摘要字段全等，派生工件摘要随实际构建改变，不推断其漂移原因。ROOT10 包含本片合同/ELF/派生变化。完整原 formal 中生产画像与 checked source 全等；脚本中的 Broken pipe 诊断保留，最终到达原债务门，不改写为全门通过。

## 实际 guest 与证据边界

新 raw 为 100663296 bytes，SHA-256 `dded903fbc4efe3af6a59f1bfd05c4b6f60b6948d2b48f071d3e64d2eb6f70bf`。使用既有获授权外部 C4 测试 key 独立运行原 authoring 命令；未读出或归档 key bytes。正式脚本因债务门停止，独立 raw/guest 的通过不改变其 RC=1。

实际 Assembler ELF SHA-256 `8c4ad5b173beb06de7b5c0174c400deb5d774cb54aff0ad62c1f5766ad6c1423`；实际反汇编的 prepare call/return 为 `0x224e/0x2252`，入口 `0x2568`。原 call 返回 Ok，直接读得 396-byte preparation、1 normal workspace、2 actions/2 nodes；SHA-256 `8516b1074b419c6afd3019976ff76b8784aa23da1b83b0bb871e135905fd3538`，随后同一原 Assembler Ready committed。

guest 启动的是归档中的实际交付 SoS/HS，不是 debug ELF。独立 observer types 生成器为符号/布局提供 debug 和 normal 对照：normal diagnostic ELF 与交付 ELF 的 11 个 SHF_ALLOC sections 全等，完整 ELF/header 不等，收据明确记录该差异。

该 guest 是当前 C4 十一根健康准备闭包，Identity 仍在该旧 roster 中先 Ready；它不证明 M1 九/四根编排、Identity 未就绪故障隔离或普通服务/用户 launch。本片没有新增 reboot/mount 故障矩阵；历史 C4 验收仍只适用于其原固定输入。Assembler Ready 后仍沿原 idle，后续普通 launch 属 F1/F2/BP3。

## 固定输入与磁盘

最终 formal 前后同一选取范围有 645 条 tracked 构建输入记录：643 份现存源码/配置字节与 mode/hash 保存于 `fixed-inputs/`，另两条为删除的 helper/tests。前后与归档源码全等；不宣称该计数与旧证据的不同范围相同。十五份实际 ELF、guest 固件、原观察脚本、布局/debug ELF、preparation bytes 与所有日志逐项保全；四份 raw 副本仅记录 byte/hash，归档排除 raw、DER/PEM、Cargo target。

归档 18278516 bytes，SHA-256 `752561ef50b35abfd71b7852badebb175d8abf555bb434d594f9831d6adcdf40`；842 个成员、841 项 payload 的 bytes/hash 全部逐项读回验证。

本轮自有 `/tmp/scriptos-b1-assembler-seed-target-20261006` 已在实际 ELF/输入/归档保全并读回之后删除：5311 个文件、2681863266 逻辑 bytes、2646480 KiB 分配。未删除共享或 reviewer Cargo target；证据临时重复副本将在固定提交和归档回读后清理。

scoped rustfmt（生成画像保留生产 stdout）、Python AST、两 change 的 OpenSpec strict 及 `git diff --check` 通过。

## MM 表的文档补充（2026-10-06）

`c0966766` 已把 Assembler 的 MM Endpoint 从 slot 5 改为 4，并同步 SYSTEM/normal 的同一 `M1MmClientContract` 来源；[M1 source §3.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#31-qemu-本地-mm-合同) 的表格漏同步，仍写 5。后续限定文档修复只将该格改为 4，与五 handles 的共享构造器、两侧 MM contract 和原 `m1_mm_local_contract_keeps_assembler_operations_and_slot_together` 测试一致。

该补充未改产品或原归档。按实际源码和原固定提交测试核对同一 slot，OpenSpec strict 与 diff check 通过；未重跑 Cargo/guest，原 B1/F1/F2 验收边界不变。
