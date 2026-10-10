# F1 ordinary SYSTEM 共同身份切片独立复验

固定产品提交：`bc5c2f035c5c898486d3db595d186e5e6fdc18b0`。本轮接受 [Native launch tasks 2.2](../../c5-native-application-launch/tasks.md) 的局部 kernel/wire 交付；随后完整 formal gate 确认一个独立 binary 构建缺陷，已按原 change 的 task 2.3 立项。2.1、2.3、完整 F1/B1、普通 MM Prepared 与 guest 在此固定审计中仍开放，不能由本轮通过宣布 OS 已完成启动、登录、shell 或 `/app`、`/deps` 执行。

本轮只新增 review、[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-system-identity-20261005-manifest.json)和[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-system-identity-20261005.tar.gz)，产品实现未改。权威输入为 [Native ABI v11.1](../../../../docs/interfaces/kernel-abi/native-abi-v11.1.md)、[AuditRecord v2.1](../../../../docs/interfaces/kernel-abi/audit-record-v2.1.md)、[F1 implementation plan](../../c5-native-application-launch/implementation-plan.md)、[共同 assembly/launch 设计](../assembly-identity-design.md)及[实现方证据](../../c5-native-application-launch/evidence/20261005-f1-system-identity.md)。历史 User-only 审计是修复前输入，不再描述当前 kernel/wire。

## 按 task/spec 核对

| 要求 | 固定实现与周边边界 | 独立结论 |
|---|---|---|
| 2.2 普通 SYSTEM 使用已有身份及共同启动机制 | `lifecycle.rs:221/243` 的 `System { assembly, package_instance }` 使用既有非零 u64 ID；Assembler issuer；StartPrepare/Stage/Commit 沿原事务，普通布局使用 ServicePager | 不新增 ServiceId 或另一启动路径。高位 u64 与 sealed caller 投影通过；BootRoot 专用 Ready 入口拒绝普通 System |
| ABI §2：Prepare 在 Move/资源修改前核 sealed scope 与 descriptor/layout | `lifecycle.rs:13663` 核 subject/package、descriptor assembly 与 layout seal；mapping charge canonical 校验独立存在 | descriptor/layout/charge 一起改成另一个合法 assembly，或 descriptor/charge 一起换 package，仍不能越过原 sealed scope；四行提前拒绝保持 source、budget、layout 和空 process 槽不变 |
| ABI §2：Commit 重验 scope/context/issuer/layout | `start_commit_preflight:15443`、`recheck_authority_scope:20516` 核 workspace/subject、issuer、ABI、epoch、期限与 pager/layout | 11 行终止拒绝走 StartFailed；Move 源恢复一次，staged budget 退回，draft budget 保留给 D90 finalize；重复 Commit 不再次改变资源 |
| request deadline 与 permit 内在 deadline 分离 | `validate_start_operation_request:25350` 拒绝过期调用尝试；有效 permit 的 scope 到期则终止；Consumed 返回原 committed fact | request deadline 小于/等于 now 与错误 epoch 的三次尝试均保持 Prepared；随后在 scope 到期前提交成功。已提交 permit 到期后仍重放原 epoch/sequence，不产生第二次启动 |
| ABI §1：Receive identity 唯一 canonical 表示 | `shared/kernel_abi.rs:2097/2154/2177` 固定 System=2、Assembler=0，primary==issuer revision、role==common package；SealedCaller 使用同一投影 | 手写 56-byte 独立向量核高位、零值、tag/reserved、四份 alias；协调更新成另一 canonical identity 可以解码，但这只是结构检查，不能产生 authority |
| ABI §3：Fault owner 观察与 reply authority 分离 | Fault revision 2，40-byte owner：id=package、generation=assembly，id==common package；FaultEnvelope 192 bytes；kernel publish/bind 在修改前拒绝别名 | 手写 v2 信封核两 owner 的 package alias 与旧 revision。更换非零 assembly 得到另一合法观察；decoder 不认证来源，live reply/route/epoch 仍由原 kernel gate 负责 |
| ABI §4 / AuditRecord：四身份、provider 重复字段及失败输出 | Audit revision 2，656 bytes，四份 identity 复用唯一 checker；provider package/workspace pair 为 `[id,0]` | 四份不同合法 System 身份分别接受；128 identity alias、16 provider alias、旧 revision 均拒绝；20 次 typed encode 失败保持整个 A5 输出不变。身份不要求四者彼此相同 |
| ABI §5：持久身份授权不可由 wire tag 推断 | UserRecord/Membership schema 1 明确拒绝 System creator/grantor | 两项现有测试通过；本片没有交付 SYSTEM 创建用户或 membership 的持久版本/恢复授权 |
| 版本硬切及真实 Native 输入 | Kernel ABI 11 / spec v11.1，Receive 3，Fault 2，Audit 2 / spec v2.1；独立 golden、真实 ELF notes/content/closure、catalog 与 trust 输入重建 | 当前实际 fixtures 的 17 个测试函数通过。旧 ABI 10 machine profile/image/Ready digest 保留为历史，不能用于本代 exact gate |
| 2.3：普通 binary 也必须编译，而不只 library/formal-c3 | 固定 `lifecycle.rs:243` 的 `matches_issuer` 为 pub(crate)；`proc.rs:656` 从独立 `sos-kernel` binary crate 调用该 library method | E0624 已确认；单独修复必要 public 可见性并记录真实 cross build，不复制判定或改变 authority。原 33 次 host 通过不覆盖此缺陷 |
| tasks 2.1 的 immutable Assembly/exact target、machine scoped grant 与真实 consumer | 本片只建立 sealed System subject 和共同机制；现有 User-oriented NativeAction 不提供完整 SYSTEM 持久 target/grant | 仍开放；复制 wire、包名/入口、host instance 序号或相互匹配的 descriptor/layout 都不是生产启动权 |
| F2 / F5 3.1 / B1 的实际运行交付 | MM Active、Raw、Package 的 seed caller gates 仍核 BootRoot/BootServiceSet；后续普通消费者按各自原任务交付 | 不直接放宽旧 boot gate。本轮未接 ordinary MM Prepared、启动实际普通 VU、guest Ready/D90、完整 machine image 或用户登录链 |

InitialGrantDigest 的来源注释已在原 F1 中更正为“当前 v11.1 继承 v9.1 §4.3”。这是规范继承的定位修正，没有新增 digest 格式或重复立项。不同共享 provider 的 charge owner 仍可与当前执行者不同；本片的 System package alias 检查不能代替 MM/HiveBase 批准完整 typed charge plan。

## 独立执行和拒绝语料

固定 Git 提取 642 个源码/构建输入，只在 frozen 的四个既有 test module 末尾插入六个 Root 函数；每条原命令前后和最终核对全部 bytes、Git mode 与 exact overlay，生产代码不替换。使用独占 Cargo target，`--locked --offline`、`CARGO_INCREMENTAL=0`、test debug info 为 0、`RUST_MIN_STACK=33554432`；这些是 host 配置，不代表 guest 栈预算。

| Root 实际执行 | passed / ignored / filtered |
|---|---|
| shared 默认 lib，`root_f1_` | 3 / 0 / 229 |
| shared `boot-handoff` lib，`root_f1_` | 3 / 0 / 272 |
| kernel 默认 lib，`root_f1_` | 3 / 0 / 1037 |
| kernel `c4-memory-import` lib，`root_f1_` | 3 / 0 / 1133 |
| packaging `native_notes` | 5 / 0 / 0 |
| packaging `native_code_closure_corpus` | 7 / 1 / 0 |
| packaging `native_package_contents` | 5 / 0 / 0 |
| packaging lib actual PM root artifact，`--ignored --exact` | 1 / 0 / 157 |
| packaging lib actual MM root artifact，`--ignored --exact` | 1 / 0 / 157 |
| shared lib `schema_one_rejects_system` | 2 / 0 / 230 |

10 条命令首次通过、0 failed；共 33 passing executions / 27 unique functions。Root 六个新函数在 shared 两配置、kernel 两配置共执行 12 次；另外 21 个现有函数各执行一次。ignored 的 scale test 已由上一轮 F5 独立复验，本轮未重复。没有 Root full suite、release/cross、生产签名、QEMU 或 guest。原 warnings 和 stdout/stderr 均保留。OpenSpec strict 检查已通过，只证明 change 格式。

每个 shared 配置执行以下独立手写字节语料；两个配置复跑同一 corpus，不把配置数乘入唯一行数：

- Receive identity：32 个单字节 alias 漂移，4 个 tag/issuer/reserved 拒绝，7 个零字段拒绝，共 43 negatives；一个 canonical 正向和两个协调 alias 正向。process slot 0 合法，高位 u64 原样保留。
- AuditRecord：四身份起点为 40/96/264/400，各自四个重复字段逐字节 XOR，共 128 negatives；provider pair 480/496 共 16 negatives，另旧 revision 1 拒绝，共 145。20 次 typed encode 失败分别覆盖四身份与 provider pairs，656-byte A5 buffer 全等。
- FaultEnvelope：两个 owner 起点为 88/128，32 个 package alias negatives、一个零 assembly、两个 tag/reserved、一个旧 revision，共 36。canonical 和另一非零 assembly 共两次合法解码，encoder 对照手写字节。

每个 kernel 配置执行同一组四行 Prepare 拒绝、11 行 Commit 终止和一次三拒绝后成功/重放序列。Prepare 包含协调 assembly、package、二者及 epoch 漂移；Commit 包含 prepared context subject/workspace、scope workspace/epoch、BootWired、scope 等时/过时、now epoch 与旧 ABI。终止后 source Move 恢复、pending/occupied target handles 为零、sealed caller 拒绝；draft 仍待 D90，不能把局部恢复说成 guest 物理回收。这些私有 fixture 状态改写用于验证 defensive invariants，不证明外部存在可触发的状态篡改入口。

成功/重放序列使用 assembly `0x8123456789abcdef`、package `0x923456789abcdef1`，now=99/scope deadline=100 时首次成功。now=101 以新的有效 request deadline 重放已提交 permit，返回原 fact，budget 不变；这属于观察重放，不是到期后新建进程。

## 新确认缺陷：普通 kernel binary 的 crate 可见性

在上述独立测试收尾时，实现方实际重跑 `crates/boot/verify-formal-abi.sh`，在 ordinary `sos-kernel` none-elf binary 的 `proc.rs:656` 出现 `error[E0624]: method matches_issuer is private`，实际 RC101，尚未到 profile/cmp 门。Root 对固定 Git 的 library predicate、binary 调用、`main.rs` 的独立 module 与 Cargo target 边界作静态核对，并保存完整原日志的 bytes/SHA；这不是 Root 新增 cross 执行，也不改变前述 10 命令/33 passing 计数。

原 F1 的 [tasks 2.3 / implementation plan](../../c5-native-application-launch/implementation-plan.md) 已记录最小修复：同一 predicate 公开给必要的跨 crate 调用，文档明确它只检查事实形状、不能认证输入或铸造 authority。禁止复制第二套判断、放宽 subject/issuer/package 关系，或把完整 profile/guest 的其他门混入修复。Root 归档保留实现方 ordinary binary 重建 RC0 日志及一次 Homebrew cargo `+stable` 的工具调用 RC101；成功日志属于未提交修复 WIP 的实现方执行，待独立产品提交后另行验收，不能反写为 bc5c 已能构建。

## 实现方工件与证据对账

[实现 receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-system-identity-receipt.json) SHA-256 为 `03f39de8afb8a073e3e1fc5353f023efa21650c82518026558c599b52f55f809`；[实现归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-system-identity-logs.tar.gz) 为 5377564 bytes、549 regular members，SHA-256 `f8f93abb9eecdc5041120f34eb67895daf5e4a5c6163bdaf9e8b3598238a800a`。125 个产品输入、481 个实际构建输入、28 条命令日志与六项工具输出逐字节核验。480 个构建输入等于固定 Git；唯一差异是 `lifecycle.rs` 的一条 cfg(test) InitialGrantDigest 注释，与声明的 exact diff 一致。不能声称全部 481 个 build inputs 与最终 Git 一模一样。

| 已归档 actual ELF | bytes | SHA-256 |
|---|---:|---|
| formal kernel | 2443624 | `568b8c0c20a40f5c083d33a7c068f9aec268b2f07b10b6350f08f6e22fcf7277` |
| PM | 43968 | `145ac84d5fb24566988fce5143d82600b531e9f453b6c7e8bedfbedc7d7909a7` |
| MM | 679624 | `f5e6d55aa18f4fca8304d644437f8d79bbe20fb701bc6ba48eebe09b12aafded` |

ELF64/RISC-V headers 与 archive members 对账后，Root 提取 PM/MM 到自有目录，复验两个真实完整 root artifact producer 测试。root ELF 没有 Native ABI PT_NOTE；ABI 11 lineage 来自实际编译源码记录，转换器按当前 plan 编码 ABI。本轮不能用“转换通过”推断任意旧 ELF 都会被自动识别/拒绝，也不能据此宣布 machine 批准、生产签名或整机启动。

实现方最终 shared 383、kernel 默认 1037、c4 1133、services/runtime 273+35、packaging 32 targets/367 passed/12 ignored 与实际 kernel/PM/MM cross build 成功，分别属实现方执行。真实 fixture 最终连续构建 16/16 内容与 source revision 相同，原 provenance checker 和 Root corpus 通过。对比脚本的 exact argv 未保存为独立命令记录，保留这一证据粒度限制。

失败历史完整保留：`packaging-all-final` 为 exit 101、325 passed/1 failed/12 ignored，失败源于并行 shared 编辑导致两次实际内容构建 source snapshot 不同；后续冻结来源的 `packaging-current-source-pair` 为 exit 0、367 passed/12 ignored。最早 shared tail wrapper 的 cargo exit 未捕获，日志 211 passed/13 failed 不能算成功。其他 golden/catalog/helper/link 参数失败也保留；不把重试与跨配置结果加成“唯一全套测试数”。

## 重建与剩余验收

本轮归档复用已发布 [MM 固定源码归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-local-contract-20261005.tar.gz) 的 535 个不变文件，另存 107 个 delta/new files；清单固定父归档 SHA 与逐文件来源，全部 642 文件对照本提交 Git bytes/mode。实际 PM/MM ELF 从固定实现归档的指定 member 重建，避免重复存整份 5.3 MB 工件归档。保留 Root overlays、命令、原始输出、观察、验证与打包脚本；准备期 inventory/draft-QA 单独标为历史资料，不当作 bc5c 固定实现结论。

先关闭 F1 2.3 的 ordinary binary 构建缺陷，再由原 formal-profile-artifact-reconciliation 重建同代十一 root 的 C4 回归输入。M1 双 VM 是另一交付边界：原 B1 producer 仍须闭合 SYSTEM/normal 的 9/4 roster、kernel、machine/profile/image/Ready、grants/lease 与 seed 失败回收，不能用旧 C4 十一 roots 代签。沿 F1 2.1/BP1/BP2 固定已批准 immutable Assembly 与 exact target/授权来源，再由 F2 普通 SYSTEM loader/MM Prepared 消费；之后才可按 D4/F3/G1 与 namespace 任务验收真实登录、普通 shell、应用和 `/app`、`/deps`。历史 ABI 10 QEMU 成功不代签本代 ABI 11。

架构债务计数的 PID/Message 808/800、HPA/GPA 624/610 仍是真实阻塞。对既有计数证据、固定 source diff 与 checker/baseline 对账，F1 两类匹配增量均为零。退役 owner 已由 [C6/C7 closed-world cutover](../milestones/closed-world-cutover.md) §15.6 固定；[计数完整性复审](20261005-architecture-debt-count-recheck.md)只关闭计数执行/解析缺陷，未关闭真实超限。按原退役集合和替代 consumer 交付修复，不能调 baseline 或删除匹配词冒充债务消失，也不把整组旧服务退役混入 2.3。

独占 frozen/Cargo target 在归档读回、最终 QA 和发布验证后清理，小证据保留；共享及其他 agent 目录不动。
