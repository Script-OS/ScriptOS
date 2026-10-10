# B1 kernel receipt 窄修复独立复审

固定实现 `bb302c063a98f72e99ed63829ccd48dd24b9a4c3`，父 `6bda10999b83fc0410bab8a3bfad665248f60737`。原 `2.3-kernel-receipt-identity` 的窄范围验收通过。Root 没有修改产品；整体 `2.3-kernel-identity`、B1 2.2/2.3/2.5、native local loan/composite/parent release 和 guest 继续开放。

## 原 task/spec 对照

| 原要求 | 固定实现与独立结论 |
|---|---|
| source v2 §4 完整九元组不串 VM/parent/local bounds | 原 KernelBootstrapReceipt 保留 Option<M1LocalSourceIdentity>；原 matches_bound 全等比较 Some/None 与完整 tuple，并保留原 attempt、slot、epoch、local digest、policy、block、inventory、floor 和 sequence 比较 |
| 原 receipt preimage 保留身份 | v4 domain 中原 lease 字段之后加入 exact canonical120，None 加 zero120；合法 Some 的 VM kind 非零，不能与 None 扩展别名 |
| 原 mapper capability 与 preparation 来源必须一致 | 原 finalizer preflight 比较 aperture 的 opaque source identity 与原 current lease identity；原唯一 constructor 捕获该 lease，同一摘要 helper 被实际 receipt_digest 调用 |
| 不能用数据 tuple 取得 native loan/route 权限 | 原 single-kernel prepare 在 bundle 解释前拒绝 Some；没有 route factory、Borrowed 状态、映射权限或 parent release 新入口 |
| 旧 single-kernel 与原 metadata 检查继续成立 | None/None 正向与原十项字段/sequence 漂移拒绝通过；原 execution-record method 委托同一 receipt predicate，原 physical workspace/root/VMID/hart 与 finalizer backing核对保留 |

固定 diff 只有三份原 HiveBase source/test 输入及既有任务/plan/证据。新增 mapper getter 只观察既有 opaque backing 的 copyable身份，close 前后保持身份不表示 closure authority。

## Root 实际控制

Root 从 fixed Git 冻结657份输入、22,325,412B，生成独立目录与 host/native targets。两份私有 harness 仅重映射绝对源码路径；原 receipt struct/impl、旧 matcher、新 hash helper、formal_hgatp helper与完整 effect-free planner region共有10项 exact byte QA（含旧源码join父提交）。源/ledger/reservation/platform/private mapper编译原模块；host仍有原 Device/hart/HS adapters与三种kernel shape stubs。Native release 库覆盖原 production finalizer/constructor/delegation，不能把 host stubs 当实际 kernel execution。

| Root command | 结果 |
|---|---|
| 精确旧 matcher + canonical SYSTEM/normal Some Bound | 0 pass / 2 expected fail，exit101 |
| 修复后 default receipt/hash/Bound/Some admission gate | 4 pass，exit0 |
| 原 C4 module harness，serial、无nocapture | 148 pass / 0 failed / 0 ignored，exit0 |
| actual ScriptOS Native HiveBase formal+C4 release library build | exit0 |
| actual ScriptOS Native HiveBase default library check | exit0 |

最终152 test executions /148 distinct names；旧两反例单列，不计 pass。两私有host锁除各自package外均有32项dependency tuples、29项registry packages，全部精确在仓库Cargo.lock内。Host stable1.98.1与Native nightly-2026-07-20，locked/offline、jobs2、incremental0、64MiB compiler stack；Native使用原JSON target/build-std与immediate-abort/stack-sizes/jump-tables flags。控制只证明本片 identity消费与编译闭包，Some gate fixture 的字节故意无有效 bundle；不是正向 authenticated M1 preparation。

Root实际 rlib为3690230B，SHA-256 `8f6645695446218ff0bea839db7d9b6f06cc3d37d63d18672cdba81030752d59`。peer rlib为3688606B/`c1a174e7b831146a902f77b8fb229fc0c9f3b04aed701e11d2379f6f97bc3bdb`，二者字节不同；两份均分别保留构建输入和结果，没有从差异推断产品回归或其成因。它们均为库，不是standalone boot ELF、完整boot stack gate或guest证据。

## 固定输入与归档回读

Root在全部控制后再次将657份frozen/retained source逐字节join fixed Git，664项最终source/lock/artifact QA全部通过；保留98份实际raw `.d`，从中观察到103个fixed仓库输入，全在冻结清单内。完整snapshot与`.d`是不同范围，未声称process read trace或external toolchain完整读集。

Luna独立回读peer archive：1611748B/SHA `431dc53197534731626fa1ff1f6fdf109ee51ce1cb4ae082e7c6848a6183761b`，345普通成员/344payload，总12,020,481B，逐项manifest/bytes/hash对齐。110个repo/repo-explicit输入全部join fixed新提交；107同父，3个改动分别为boot_kernel、boot_private_handoff和新增identity tests。739个external hash-only条目只核metadata，没有打开外部路径；最终4/148/cross2与旧red2按原日志区分。首轮Luna expected-panic/nocapture parser误报保留，修正后26项QA通过。

Root排除控制也保全：第一次C4 compile因冻结目录漏带原5044B DTB而没有test summary；按fixed Git及peer input逐字补齐后serial148通过。早期runner在summary assertion之前未保存Cargo exit，因此不补造其code，仅记录外层exit1和原stderr。另一次depfile collector未同时canonicalize macOS `/tmp`与`/private/tmp`，修正metadata后通过，未重跑已通过Cargo。均不是产品red，也不计最终152。

## 原 B1 后续闭环

整体 native migration 的资源/owner事实另见[原composite审计](20261006-b1-native-owner-closure-review.md)。原B1 `2.3-native-owner-composite`明确保留Pending；positive authenticated M1 planner/approved route须与原local loan/resource publication/typed terminal共同闭合，不能靠此receipt片解除NativeNotAdmitted。原resource-startup与actual完整producer独立处理，normal延后activation沿B4。

本次完整证据与source/commands/raw `.d`/rlib/排除控制封存在[Root evidence](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-owner-and-kernel-identity-fixed-20261006.tar.xz)，逐项摘要见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-owner-and-kernel-identity-fixed-20261006-manifest.json)。Root自有Cargo target将在封存全字节回读后清理，cleanup receipt另存；其他agent目录和README/docs WIP保留。当前启动后登录、shell、普通应用与`/app`、`/deps`实际运行仍未验收。
