# 实际 PM Stage、Commit admission 与联合 staged death

2026-10-19 原完整验证完成。归原 C5 initial capabilities / 2.1y.3 与 handoff 主链，不新增任务 ID、勾选或 M1 完成结论。

## 当前实现

基底 `18b1e546170f07aabf6197eaae59b84aa889a5c2`。12 份 Kernel 源文件将原 publication-owned staging 接到真实 canonical PM 路径：首次 Move→Receive→Acquire 保持 fresh；只有已实际 Acquire 的 exact raw/owner/target/canonical grant 能 StageSelf / StageHandles，Commit 使用同一 retained coordinator。Stage 不能用缓存 Some、历史控制句柄、同型对象或其它 owner 代替当前真实 Acquire。

实际 Stage 重验已有 Acquire 的原 raw/owner/target/canonical grant，并沿用原 descriptor、attempt、LA/MC/target 等准入门；Move/Delegate 来源的当前 grant 依原合同在 Commit 重验，不新增 Clock 规则。共享 retained-space 校验仍以 exact coordinator 收窄；旧入口传 None，不引入通配 owner。ProcessSelf、Move、Delegate 仍沿原 pair 和真实 Objects；失败批次不抹掉先前成功 stage。

PM 死亡路径在首 effect 前完整选择 ordinary + Boot children，并联合预检原 MC/AS、Wait、provider、ledger、source 与 staging。fresh 控制句柄可在同批 escrow；staged 控制句柄必须 unique occupied、pinned 且 owner 精等。预检用原私有 Slot 投影回滚后的 source snapshot：恢复所选 Move 的原 raw/generation/capability，解除所选控制 pin，保留其它项，拒绝无法解释的 staging/SourceReserved。只把一个 expected-after snapshot 交原 PreparedBootPmExit，不增加第二份附件表。

提交顺序为原 provider closing → ordinary 真实 Objects rollback / StartFailed → Boot cleanup → actual source 等于 expected-after → PM freeze / Term / joint Wait / ledger。失效或撤销的来源仍允许 exact retained custody 清理，不重新要求 Live owner。实际 normal PM、ReadyFailed 与 formal exit 使用完整 Objects；历史 Device-only adapter 只留测试。monotonic live_requires_ipc_reclaim 和原物理回收门保持，当前真实 final table 的 typed cleanup 与历史 Term 附件观察分开，禁止二次释放。

## 实际验证

当前 final-v5 两方法短诊断已实际通过：2P、0F、0I、1630 filtered。第一方法覆盖真实 PM Acquire、StageSelf/Move/Delegate、Commit/replay，以及独立合法 Acquire 后的 wrong-owner/old-slot/wrong-target/narrowed 控制拒绝。第二方法覆盖实际 staged PM death、MC/Wait/provider 零效果拒绝、source 恢复与 Term 附件、Buffer 2→1 引用，以及原 ordinary child 的 Release/ACK、Completion/late Close。短诊断不是完整 roster，不是 Native 或 Guest 证据。

三个完整 Kernel profile 合计 4413P、14 原 ignored、0F、0 filtered、3 个实际测试 exe。旧方法 Counter、ignored 原因、shouldpanic 与执行次数全部保持，仅 SourceCaller 增加两个固定 PM 方法。default 实际 candidate-v3 的 1196P/4I 与 formal 实际 candidate-v4 的 1590P/5I 按真实 exe/.d、有效 features 和仅 cfg 排除测试文件的差异作有界投影复用；保留其原版本、label、request 和时间，不称 final-v5 重跑。SourceCaller-full-v4 在最终 v5 全部源码上、使用新 Native-v4 的原 public22 与 opaque2 输入完整执行 1627P/5I，输入与源码稳定。

最终 fresh 原 producer 的 20 calls、Native13 全部通过；原 15 executions、139 outputs，188 inputs 中 185 公开输入实际逐字核验、3 opaque 只核 stat，原 before/after 全等。双 Kernel 各 54 runtime + 1 bootstrap + 1 restore 原门、14 fixtures（8 阳性/6 拒绝）通过。16 ELF 按原节表实测：两 Kernel .text 各 +13050B，.bss 均 30908416B 不增；runtime 最大 248416≤507904，bootstrap SYSTEM64192/NORMAL64032≤65536，restore0，预算未抬。strict SYSTEM9-v4 实际 21 events、九 canonical Ready 对、同 frame/PC+4、restore/finish，GDB/QEMU 返回0，无 timeout，原 inputs 与 714/712 源稳定。SYSTEM9 只签 Root Ready 回归。

冻结前 review 发现 wrong-owner 负控被 wrong-grant 遮蔽，v2 改为独立合法 Acquire 后 Close 的对照场景；这只是负控修正，不作生产缺陷结论。

全部失败谱系保留：v2 default 与 Native 编译因 coordinator helper 可见性失败；v3 formal 的旧 case3 oracle 仍期待已被新 whole proof 合法支持的 staged pair 受拒；v4 SourceCaller 的新测试 snapshot closure 借用编译失败。分别以 pub(super) 最小可见性、旧 case3 期望与新 closure move 捕获修复；原门均未放宽，原日志和已保存 exe/.d 不覆盖。错误输入的旧 whole-fresh 证明仍拒 source drift。

## 有限边界与接续

本片交付 Kernel actual PM Stage/Commit/联合死亡路径与 Host actual Runtime 场景。诊断中的物理尾只证明 ordinary child 的原回收；ordinary staging 回滚后，PM source 仍各持一个 Buffer 引用，不签 PM source 或 whole-generation 物理闭合。旧 strict SYSTEM9 仅能证明 Root Ready 回归，不能签普通 Guest staging。

后继还须补 genuine dynamic ordinary caller 的正式 operation 准入：当前 trap prefilter 只接受 ThreadExit/ProcessExitDeclare 与 active Yield，CapInvoke/Wait 仍被拒；后续 Snapshot/ReadControl/Close/IPC 不能借 BootRoot guard。该缺口归原 F2/2.1/第7 healthy/owner-client 接续，不改本片已验实现。

后继直接贯通原 Assembler→MM Prepare/Seal→StartPrepare→Native PM Receive/Acquire/Stage/Commit→满足完整 EntryContract 的首 SYSTEM ordinary Guest、Namespace 实际读取、退出与 D90。最小有效只读 Namespace 要复用原 Assembler namespace/Actions owner 和 Package immutable 内容、当前授权与 typed 生命周期；CollectedLaunch.sources 为 code + publication coverage，并不覆盖整个 namespace，也不授 Namespace 权。若原所选 contract 要求 provider，真实 producer 同闭环处理。不改 selection、不删除 Required、不以空表或类型标签放行。

完整 normal/User/E2 VFS、provider-owner-client-bulk/Device、whole-generation 物理尾、Assembler 持久 consume/typed Close/行回收、真实 profile 日志满及完整 Unhealthy 尾仍按原任务与证据开放；Native24 full1280→原有界 RAM DeathJournal→exact ACK 的有限 child 路径已交付。父 7/8/F2/DYNAMIC/M1 保持开放，142 项 checkbox 原字节、顺序与状态保持。

## 证据与磁盘

本地证据目录：`target/evidence/m1-20261019/actual-pm-staging-and-death-v1/`。最终 Native 产品：`/Users/lordcasser/workspace/scriptos-artifacts/m1-pm-staged-death-18b1e546-20261019-v4`；SYSTEM9：同前缀 `m1-pm-staged-death-18b1e546-system9-20261019-v4`。历史 v1/v2/v3 产品、所有失败 request/log、已保存 exe/.d 均保留。

- 最终源码候选 `execution-candidate-v5.json`：118110B / `4141d8d714495a4e2b6dac1b7ce3b48b069ff35324c2a44966866010830d5bd8`。
- 候选谱系 `candidate-v5/freeze.json`：380608B / `0f49c5c618208d8c64b5cbf9b062962e92f944a74e5f5498e24bc79ce06fd2df`。
- 完整12源patch `candidate-v5/whole.patch`：81971B / `296d2aab910753e037b4ba35cff72a47bdafb87e1e22736daf4f5b54d861a2db`。
- 执行索引 `final-execution-manifest-v1.json`：327182B / `73f8a0b97238a9030037362b1e3d983513a551abb677b77b0207db42ffec2d87`。
- 完整roster `full-roster-audit-v1.json`：1784B / `f5803b2e0db3bdd8ab628e8b75329dccaa7233390bf3071eaefe238d70bfcac8`。
- default/formal cfg投影 `profile-cfg-projections-v5.json`：6493B / `6d0450dcf4d4af97c307c450278e7e953d78778d658825e34de74705f27fa286`。
- 实际全量SourceCaller `source-caller-full-v4/receipt.json`：191997B / `6478c03f4acd07f5c3cb0ccfdf0577013a012a5bebef6e84a692cf11904830e6`。
- 原Native188输入审计 `native-all-inputs-audit-v4.json`：48521B / `68fc15b9e516dc2911a28347fc9b51fa27e3d583f7c3228de7c0e7f64a7c2d6d`。
- dual linked门 `current-linked-gates-v4/receipt.json`：167417B / `e6dd2e547f9795b85f977a8d9fbb6c92ffb6ddc5345c700aa6d2baa15d480047`。
- strict SYSTEM9 `system9-receipt-v4.json`：3917B / `9f54530bf0f8d3a89a9c749eefa381fbebc95706263e7f8c657c5df79f533b4a`。

全部作业结束、root/reviewer在原件保留时独立复核后，仅按精确清理提案移除本片六个已结束 Cargo cache/home，共 8342021784B（以正式清理收据为准）。Native v2/v3/v4 每侧68公开cache输入转历史，117公开输入与3 opaque stat、全部产品/Source/raw/证据/保存测试exe与.d保留；global registry/git symlink目标不跟随、不删除。

agent 未读取、解析或哈希外部 opaque Source/raw/private handoff、私钥、Guest argv/env/provision 或私有 layout 字节；仅原 producer、编译 Rust 与原 verifier 内部消费。
