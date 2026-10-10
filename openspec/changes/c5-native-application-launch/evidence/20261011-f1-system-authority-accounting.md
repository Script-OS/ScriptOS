# F1 SYSTEM issuer 内部额度结算

状态：内部实现及 Host/RV64 原门通过，独立 v214 接受有限 task 2.1u；完整 F1/F2/M1 开放。

## 实施边界

复用原 `StartCommitAuthority` 的 11 槽 LA 表、原 permit 与 D90 recycler。
SYSTEM issuer 绑定 exact Live owner、workspace/generation、ABI/class、deadline
和 child/draft/staged 上限；只通过 trusted internal 方法产生 exact SYSTEM child。
issuer 不可直接 StartPrepare，child 不可扩大主体、workspace、ABI/class、期限或额度。
derive 的 table/LA/child capacity 全部先检查，再共同安装 child 和结果 handle。

StartPrepare 同时扣 child 与 parent draft；两种原 staging 入口同时计 staged。
原 Commit/Abort 只释放 staged。Consumed/Aborted permit 保留 parent 的完整
ObjectRef 与授权 epoch，即使 child 已退役复用，target 最终回收仍只向原 parent
generation 退一次 draft。closing、owner 已退出、期限或 epoch 耗尽不阻断终局结算；
父槽必须等待 children、staged 和全部 draft debit 收口后才推进 generation。

本片没有改变 ABI14 的 MetaClose/Duplicate、dispatcher、descriptor 或生产初始表。
测试的 Assembly/PackageInstance 数字是 fixture，不证明生产 runtime 名字分配或准入。
machine approval/source/reservation/delivery、ABI15 operation 2、assembler 名字关联、
普通 MM/Start/VU/pager/Exit/Fault 及完整 F1/F2/M1 继续开放。
当前 trusted mint 要求 owner 已 Live；后续 machine 初始 producer 必须沿原 boot draft
容量 token 与 typed producer 联合交付，不能放松通用 `start_fact` 语义。

## Host 原机制验证

固定 `nightly-2026-07-20`，offline/locked、jobs=2、incremental=0，沿原
`RUST_MIN_STACK=33554432` 分别编译并执行原 kernel formal-m1/default lib test。
formal-m1 **1266 passed / 0 failed / 4 ignored**；default **1106 / 0 / 4**。
8 个新增用例在两个 stage 都实际执行：

| 用例 | 实际覆盖 |
| --- | --- |
| SYSTEM9 A/B | 9 次原 BootRoot reserve/Commit 后占原 9 LA 槽；issuer+child 使用剩余 2 槽。A Commit/退役后 B 复用同槽新 generation，两者父 debit 同时保留。 |
| 父 draft=1 | A 尚 Live 时 B 可 derive，但 Prepare 返回 ResourceExhausted；LA/table/epoch/sealed AS 不变。A 原 typed D90 完成后 B 才可 Prepare。 |
| 父 epochMAX、owner 先完成 | 父 closing 保留 debit，先完成 owner 的真实 D90，再退 child/Close permit，迟到 target D90 才归还父槽。 |
| Prepare 拒绝 | 原单槽结果容量不足、wrong seal 的原 OperationDenied，均不扣父/child 或移动 AS。 |
| derive 拒绝 | User/BootRoot、错 workspace/ABI/owner、期限/额度扩大、错 clock epoch、deadline 等于 now；分别隔离结果表满、child 配额满与实际 11 LA 槽满，均零修改。 |
| batch staging | 原第二项 retain 失败恢复第一项、source/target table、permit pin 和双方计数；成功的两个 handle 同时计费，另一 child 被父 aggregate staged 上限拒绝。 |
| closing 后 Abort | 原 Commit 失败或 Close 产生真实 Aborted permit，staged 释放、draft 保留；退役 child 后沿原 recycler 退款一次，重复 target 回收零修改。 |
| 独立过期 | deadline 到期使原 Commit Abort；随后 canonical Close、child/parent 收口和原 recycler 退款仍合法。 |

Consumed targets 使用真实 resident mappings、Fault publication、D90 freeze/reclaim/scrub
与 `prepare/commit_published_d90_final_release`，产生原 CompletionRecord；旧 A 的
Close/Completion/reclaim retry 不改变 B 或复用后的父 generation。

Aborted 用例只验证**真实 StartPrepare/staging/Abort 后原 D90 permit recycler 接点**，
未伪造 CompletionRecord，也未直接调用 parent settlement helper。
当前 published final-release 明确拒绝 StartFailed，unpublished wrapper 只接受 BootRoot
provenance；普通 StartFailed 的 fault/view/AS/typed handle/Completion 完整生产闭环
仍由 F2 联合门负责。本片不把 focused Host 调用写成该闭环已完成。

Host 原件：`target/evidence/f1-system-authority-host-v4/receipt.json`，253155 bytes，
SHA-256 `ffaba4df4fe15929dab0f8d768499d0bab8a2201a6cb4208750ff355cefb459f`。
Root full reader v2 核 933 facts / 630378337 bytes，2372/0/8 与 8 个实际测试身份，
receipt 329300 bytes / `a0823d51af9c303536473b6d2dfec47b9a5b86acf53c1f494316fb3f544ec994`。

v1 保留编译漏项失败；v2/v3 分别保留 Move AS 释放结果槽、wrong-seal status 的错误
测试期望。后续只改测试期望与必要编译修正，未放宽产品拒绝门。Host reader v1 的
计数 regex 漏掉每阶段 3 个原 should-panic tests；v2 显式保留该失败并完整计数。
所有已执行 runner/原件保持原样，未重跑旧 runner。

## 同源实际 RV64 门

Host v4、Native66 与原 static gates 使用同一 **648 文件** inventory：
canonical SHA-256 `34d4bf86d2c4c4e05a98eac2645bd766805bf7e2fdb26863bf1ee79d533022f6`。
3 个产品/测试文件 full facts：

| 文件 | bytes | SHA-256 |
| --- | ---: | --- |
| lifecycle.rs | 1746605 | 54bbb6ce4fa06dedd0cf49b191957566b690d73324aacf6de2c27817ef94cdef |
| lifecycle_system_launch.rs | 14118 | 923181fdb6e092add17a55ae6239d4135cb2f70326c913d2be34aa8974564033 |
| lifecycle_system_launch_tests.rs | 33910 | c504934e80f04961460fc82cb4e13e4b21dc047d639bd6d47dfea72defd1387a |

Native66 原 signed producer RC0，186.6645 秒，source_stable=true；20 次原调用、
17 个实际 compiler executable bindings、39 个 post-ELF 输入及原 13 Native Stack/SP
proof 均通过。产物原路径 `/tmp/scriptos-native66-artifacts-20261011`
（macOS 物理路径 `/private/tmp/...`）。full reader 核 1108 facts，receipt 379419 bytes /
`a58431010d87585a3152468703cf6b885fe42a84bcb8946d106c2b1142386d74`。

两侧 kernel 各原 **53** 静态门、各 frame16 恢复前缀拒绝及 HS **13** tests 通过。
原 kernel stack=65536、IPC token limit=507904 及原 machine/Native 资源预算未提高。
static full reader 核 719 facts，receipt 231423 bytes /
`445f67046dd5ba96769d59d17109f6cae98873c9772d12bf82b565d3e9fcbc0c`。
这些是实际编译产物的静态资源门；本轮没有 Guest、普通应用或 M1 运行验收。

## 保全与磁盘

四次 Host attempt 的 584 份 retained compiler 输出，加 Native66 原目录 366 文件，
合计 950 文件 / 921175399 bytes，在 owned cleanup 前后均完整 byte/hash 核验。
清理只删除四个 Host cache 与 Native66 cache：4814 文件 / **3229343281 bytes**；
不动共享 registry/git、其它项目或原 retained/log/request/receipt 路径。
cleanup receipt 1111991 bytes /
`631cbd77d689fbacdc2a5bf8cc2a953236e44220e7a68bfffa4b1ab2d516523b`；
post-cleanup reader receipt 368011 bytes /
`cf1b91a20f44a6b78707d28884609fa6067d1dd6caf3982bf3f94dc543419828`。

清理启动与独立 reviewer 的暂保留 cache 请求相交；原 cache 路径已明确删除。
独立读回改核原 compiler binding/file fact 与同 attempt retained 相对路径中的固定
同字节副本，不重建或重跑 cache，不把已删除的原执行路径说成仍可读取。

外部 metadata：`/Users/lordcasser/workspace/scriptos-evidence/c5-native-system-accounting-20261011-v1`。
初始 tar 96 members / 3416868 metadata bytes，610150 bytes /
`9447da248a1f0801dfad5f7116f900d303434c11a3daa88624d6ff4ffc30faef`，完整成员/CRC/tar tail
读回通过。只镜像 request/receipt/stack/fact-map JSON；compiler JSONL diagnostics、
source/tool/log/raw/ELF/library body 均不外拷。原 body 留在完整 fact-bound 的保留路径。

## 独立验收

独立 reviewer v214 接受 `ACCEPT_FINITE_C5_2_1u_INTERNAL_ACCOUNTING`：648 源文件、
Host 829 实际路径 facts、两阶段 8 例实际执行和上述全部原门逐项核验通过。
原 104 Host cache files 已删除，严格通过固定 retained 的完整 byte/hash 映射读回；
Native 核 1080 实际 facts 和原 366 文件。原已删除的 68 份 projection host libraries
仅以 immutable before/after 及清理前 full reader 证明保全，未冒称独立物理读回。

原审查 metadata 已固定 FD/NOFOLLOW 配对核验并逐字复制到外部
`c5-native-system-accounting-20261011-v1/independent-review-v214/`：

| 原件 | bytes | SHA-256 |
| --- | ---: | --- |
| receipt.json | 13658 | 59c496cad1ca3c8e774a199085a25dc035186dd31868ec4d967571db01d6e67c |
| host-readback.json | 528203 | 376ecb54ae9f73609fb74e2f0c1a3700c1ac3def7078b1ce49336566cf6b4f48 |
| native-readback.json | 555216 | 66a51ec00943161a6ff31c2aa6852015ebdb3aeddbd47d817c6972e6b167ca94 |

只关闭内部 2.1u，不归档本 change；后续 C7 AuditStream 回滚修复单独提交。
