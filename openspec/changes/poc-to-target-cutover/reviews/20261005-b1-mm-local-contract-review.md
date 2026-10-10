# B1 MM 本地合同与实际 artifact 独立复验

结论：固定提交 `33428fe40c8115096c89c70212367491dc2b23b3` 的 MM 局部交付通过本轮独立复验，未确认需要另立项的产品缺陷。它闭合本地角色/操作/Endpoint 值层、MM import 选择和 complete root artifact 的局部合同；原 B1 2.2/2.3/2.5 继续开放。旧 kernel 尚未消费批准后的 M1 局部输入，不能由这些 host 结果推出两个 VM 已启动或登录、shell、`/app`、`/deps` 已运行。

固定依据为 [source §3.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#31-qemu-本地-mm-合同)、[B1 tasks](../../c5-normal-workspace-runtime/tasks.md)、[implementation plan](../../c5-normal-workspace-runtime/implementation-plan.md) 和实现方的 [MM 交付证据](../../c5-normal-workspace-runtime/evidence/20261005-b1-mm-local-contract.md)。[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-local-contract-20261005-manifest.json)与[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-local-contract-20261005.tar.gz)保留固定源码、三个 scratch 测试、原始执行日志、实际 MM ELF、逐行观察和实现方证据核验。

## 逐项核对

| 规格/任务要求 | 实现与周边消费者 | 本轮结果及边界 |
|---|---|---|
| §3.1 完整本地角色、操作与 exact client Endpoint 同源 | `shared/src/system_boot.rs:246–365`；SYSTEM `[1,2,3,4,5,6,7,8,11]`，normal `[1,2,3,11]`。normal 从同一语义行投影，assembler index 为 8/3，client slot 为 5 | 与角色语义相符，不截取旧 C3/C4 index 表。Foundation 三根无 client operation；bulk/anonymous 消费者无 device/DMA 权限 |
| §3.1 操作子集依据实际 typed 调用 | block/RNG 的 device layout 与 pinned DMA；RawStore/Entropy 的 bulk；Package retained catalog heap/raw window；assembler 的 bulk/preparation heap；`runtime-native/src/heap.rs` 的 Reserve/Commit/Decommit/Release | 逐项核过调用链。RawStore 在 `bin/raw-store.rs:2823–2841` 确有两次 typed bulk 请求，并经 `call_mm_until_terminal`/`TrapCall::start_mm` 发出 |
| §3.1 独立 Ready 域绑定模式和每条事实，避免 Cargo feature 改变合同 | `shared/src/system_boot.rs:2624–2660`；显式采用 schema 6、SystemMemory v3、MemoryControl v4，并在现有合同字段后纳入 mode 与 Endpoint | 两种 feature 配置的两个 VM 摘要全等；逐行 role/operation-mask/Endpoint 的 39 个单字段变化均改变摘要；相同表换 mode 也改变摘要 |
| §3.1 严格 import/stage 后，在 trap preflight/Ready 前核完整 roster | `system-services/src/mm_registry.rs:693–716`；`bin/memory-manager.rs:184–212,235–293` | 选择器核 count、逐 index 与 exact role；32 个错误 roster 先通过 strict parser/stage，再被 selector 拒绝。旧七/十一根与旧前缀不能选择 M1 合同 |
| §3.1 请求仍经原 Active/direct Receive/身份门，授权先于 payload 解码 | `mm_registry.rs:720–759` 和既有 `resolve_requester`；`memory-manager.rs:331` 先授权再 decode，operations 来自启动 preflight 的静态表 | Candidate 104 行全部 NotActive；Active 104 行为 21 allow/83 deny；18 个 canonical 身份/传递变体与 6 个表形状均拒绝，runtime layout count 保持零 |
| §3.1 MM 五 grant、image object 7、零 argv/NoEnvironment/无 provisioning、两侧 Ready 与 package revision 分别批准 | `packaging/src/c3_system_boot.rs:448–468,890–901` 沿原 artifact owner 构建再 exact projection | 重跑既有 module 及实际 MM ELF ignored test；两侧 complete profiles、相同五 grant plan、不同 Ready/package revision、反侧/旧 profile 与 deadline/object 变体检查通过。provenance 为公开 host fixture |
| B1 2.2/2.3 实际 producer、kernel approved input/adapter、private handoff/lease 与资源闭包 | 当前 formal kernel 仍走 `sos-kernel/src/production_runtime.rs:1420–1484` 的 C3/C4 index 表 | 独立 characterization 确认 M1 assembler 两个本地 index 均不适用旧表；这是已记录的迁移缺口，不能作为 M1 runtime acceptance，也不另立同义项目 |
| B1 2.5 seed failure/health/readiness、合法终态与原 owner 的 D90；后续 F1/F2 普通主体与 launch | 本片没有迁移这些 consumer | 保持原任务开放；本轮不关闭这些验收项 |

## 独立语料与实际结果

三段测试只插入固定源码既有 test module，不替换生产分支；每次命令前后核验 639 个固定源码/构建输入的 bytes 和 Git mode，仅允许这三处 exact overlay。矩阵预期按独立写定的语义角色判断，未用生产 operations table 生成 allow/deny 预期。

| 本轮命令范围 | passed | ignored | filtered |
|---|---:|---:|---:|
| shared `system_boot::tests`，`boot-handoff` | 21 | 0 | 247 |
| 同 module，`boot-handoff,c4-memory-import` | 21 | 0 | 252 |
| system-services `mm_registry::tests`，`c4-memory-import` | 17 | 0 | 257 |
| kernel 旧 adapter/M1 index 的 exact characterization | 1 | 0 | 1126 |
| packaging `c3_system_boot::tests` | 21 | 4 | 133 |
| packaging 实际 MM ELF 的 exact ignored test | 1 | 0 | 157 |

六条 Cargo 命令均 exit 0，共 82 次 passing function 执行、61 个不同函数。其中 Root 新增 3 个独立函数、执行 4 次（Ready 测试运行两个配置），其余为 58 个既有函数。4 个 ignored 留在 packaging module 中；实际 MM 用例随后单独启用。此统计不包含实现方的完整套件或 cross 编译，也不把 JSON 行数当测试函数数。

授权矩阵为 SYSTEM 9×8、normal 4×8。独立预期为 block/RNG 仅 operations 1/3，raw/Entropy 仅 4，Package/assembler 仅 4–8，其余无权限。身份变体分别改变 workspace、workspace generation、package instance、boot generation、未知 role、合法 User subject，及 delegated、one-way、forwarded origin；都先证明 generic Receive envelope well-formed。表形状覆盖空/短/长表。

32 个 roster 变体覆盖 13 条逐位错误 role、11 处相邻交换、两侧各自少/多一根、两侧历史前缀及旧七/十一根。它们的 stream 都通过 shared strict parser，拒绝发生在本地合同 gate，避免把 parser 已拒绝的输入重复算作选择器证据。

这些 Receive 是 host synthetic identity，inline payload 没有构造完整 MM request。矩阵正向仅证明操作授权 gate 接受，不证明 request decode、MemoryControl 分配或实际 kernel 主体交接。registry 的 import/root/page/layout 和预算也为 fixtures。

两个配置观测到相同的 M1 Ready：

| VM | digest |
|---|---|
| SYSTEM | `e8ba2cdcc44348bda71f3f13b934ce9e4f86490cb6c8914afd880bc908e160a2` |
| normal | `9e009db1abe47c2f123df0b25cbaf52b21bab7443f171a70f37c64f15c016097` |

39 个不同单字段变体各运行两次，共 78 行；mode 变化另有每配置两次断言，不混入 39 行计数。

实际 MM ELF 为实现方固定 M1 RV64 cross 输出，679616 bytes，SHA-256 `f81565e4da093bcf0aacc02a8dd098eb140b13f3f3f8a5f74eb0d1cc1e0d8690`。Root 从该 exact ELF 重跑两侧 artifact test，并将字节收入归档。它沿既有公开 fixture signing/provenance；Root 未读取实际启动私钥、运行新 cross、签名 raw 或 QEMU。

## kernel 待接线边界

独立函数直接调用旧 formal adapter 的 pure helpers：SYSTEM assembler index 8、normal index 3 均得到 slot 4 的 endpoint raw `281474993487876`；M1 typed contract 要求 slot 5 的 `281474993487877`，且允许 anonymous operations 5–8，而旧 adapter 对这两个 index 均拒绝四项。两行 characterization 通过，表示剩余缺口被固定复现。

旧 adapter 仍属于已批准的 C4 generation；本片没有将 M1 roster 授权给它。必须在原 B1 中由实际 approved local input 消费同一表，并完成最终 manifest、source、private handoff、VM/workspace/attempt/lease 对账。不能通过按 root count 临时切表、扩大旧角色权限或另增运行时 policy 把这个结果视作通过。

## 证据校验与审计自身修正

实现方报告、receipt、20094-byte 日志归档及四个产品文件 SHA 均与固定 Git blobs 一致；日志归档 9 个成员的 bytes/mode/SHA 和 embedded receipt 已复核。其 shared 267/272、packaging 148/10 ignored、services 273、实际 MM 1、M1/C3/C4 三个 cross exit 0 属实现方执行，本轮仅核验这些证据，不重复归入 Root 测试数。

前置职责 inventory 记录基线 `7764e087` 和当时四文件 WIP SHA，保留该读取范围，不冒充 `33428fe4` 的交付验收。其一次有限搜索漏掉 RawStore typed call，已根据固定源码纠正并记入 `qa_correction`；这不是产品缺陷。

首次 scratch 编译因未限定 `std::println!` 失败（exit 101，0 tests），已保留原 overlay/日志，修正仅发生于 scratch。随后三个命令通过，汇总脚本因并行测试状态文字插入一条 JSON 行而漏读；已保留原记录，按显式 marker 解码并复用 SHA 核验后的通过日志，不重跑已通过的测试。最终六命令日志、逐行观察与 success 校验均归档。已有 warning 原样保留，不声称 warning-free。

本轮只新增这份 review 与两份证据文件，不改产品、不勾选 OpenSpec runtime/guest 任务。独占 Cargo target 和 frozen snapshot 在归档读回、最终 QA 及发布核验后清理；小日志、manifest、实际 ELF 与审计脚本保留。共享 target 与其它 agent 的产物不动。
