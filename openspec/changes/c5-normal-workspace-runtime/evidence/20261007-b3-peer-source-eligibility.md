# B3 原 peer import 的 current Live source eligibility

固定生产基线 `0f69dd3f2785d4fcb35b2d32797587983c550196`。本片完成原任务3.1.7的源端 effect-free 预检，完整3.1/B3、Wired、目的端准入、终态和双 kernel RPC 仍开放。

## 原 owner 的消费链

EndpointArena 从 exact local ObjectRef/stamp 读原 M1SystemImport，匹配原 owner、BootGeneration、root index 和 initial-handle-plan digest，并核 machine-approved operation subset。返回原 signed intent 数据；本地 Endpoint 返回 None，仍消费原本地 route。

BootGenerationLedger 从共同只读借用的真实 StartCommitAuthority 获取 Live SealedCaller、当前 StartFact 和当前进程 HandleTable，再接原 Active/current-root receipt、authenticated NORMAL source、完整 workspace/kernel generation/revision、canonical role、拥有的 peer capability/current stamp 与 grant ceiling。源端可以已 Started/Live但尚未 Ready。它不从缓存广告或 wire ReceivedCallerIdentity 重建 authority。

Native 原 ordinary Invoke preflight 在当前 trap/execution/root receipt 核对后消费这条链。peer eligibility 通过仍返回 OperationDenied；尚未连接 Wired、receiver-local Invocation/Buffer/Reply、双端 Audit/Budget 或终态，不能提前开放业务发布。min budget1、requested deadline落在现grant内只是本地 eligibility，不代表实际操作policy-cost、expiry-at-now、Own/Delegated descriptor、copy/attachment 或 receiver admission 已通过。

## 实际控制

原四根 fixture 沿实际 verify→semantic approval→materializer→PM/MM/Root2 Start/Ready→Root3 Start运行。两个新用例分别使用批准 mask3和合法subset1；后者拒绝同接口允许但本次未批准的op2。覆盖 staged-before-Start拒绝、Live-before-Ready正控、完整instance四字段和缺失instance、stale HandleTable generation、wrong root/plan/owner、未批准及极端 operation、Send、deadline/epoch、合法narrow budget1与budget0/rightsnone拒绝。本地alias在无peer instance时仍返回None。检查原table snapshot/capability、peer stamp、ledger health、provider WaitSource与registration不变；Restrict动作由测试显式单独执行。

本fixture的 NORMAL形状receipt/lease与Root2 provider是host构造，不是实际NORMAL4 producer、HS物理认证、双VM或guest。没有用外国process/slot/generation冒充本地对象。

| 最终门 | 实际结果 |
|---|---|
| M1 host lib suite | 1227 passed / 0 failed / 原4 ignored，RC0 |
| 默认 host lib suite | 1085 passed / 0 failed / 原4 ignored，RC0 |
| 原JSON RV64 formal-m1+c4 release lib | fresh=false，RC0；不是完整ELF/guest |
| subset gate 单因素反例 | final同一测试，仅把原mask拒绝条件旁加&&false；实际RC101，0 pass / 1 fail |
| independent exact binary review | 两项新控制+三项原Start/peer拒绝/advertisement，5 distinct均RC0；源码/binary前后相同 |

反例是新功能的单因素门控制，不是历史parent红结果。首次预检配方出现6个测试接线编译错误，修复后控制通过；原日志保留，不计作产品红测试。

## 证据与资源范围

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-peer-source-eligibility.tar.xz)保留四组668-file输入、五owned Rust的parent/final核对、actual argv/env/RC/stdout/stderr、执行二进制、RV64产物与独立review。来源检查见归档 logs/final-source-checks.json。

最终M1 binary 56766792 bytes，SHA-256 `2c7ab543958d802b83294d4021c3ba7c6faf88ed281c3530d50561cc7bef0e3e`；实际Native rlib 23337780 bytes，SHA-256 `3944cd5c6f2cf294c8afc01c7b1edd3982683ee4849eaf7649d1614990e57ba8`。最终source与当前五Rust字节相等。归档完整解包bytes/hash/mode及hardlink核对后，只清本agent专属Cargo target；其它WIP与target保留。

独立review的实际LLVM frame metadata观察：原Native preflight单函数2736→2816 bytes，新ledger helper704 bytes，Endpoint helper288 bytes，原provider Ready1200 bytes保持。它们不是完整调用链、ELF或guest栈验收。独立final报告SHA-256 `b571952e9c7f3df106073448c420a9c2186cf156584571bbd050827a0d29021b`；subset反例独立执行结果 `04b434911c270b8194b904c8c78dc99cf954b35dd3d642cf238afcc841cd6575`。

没有新增registry、proxy Process、pending table或persistent字段。未完成完整具体构型的页/栈/静态资源freeze、Native trap执行、protected current pair业务ingress、receiver readiness/policy、copy/预算/Audit、cancel/ack/replay/unknown/peer death/D90或真实双kernel RPC，本片不能关闭M1。
