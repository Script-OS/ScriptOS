# 2026-10-18：完整 completion observation 前置

## 冻结范围

基底 `d5819053d14528e127e657f89fac6a91f94afe62`。本片是 `ORDINARY-DYNAMIC-COMPLETION-ACK-01` 的必要子任务 `ORDINARY-COMPLETION-OBSERVATION-01`，先实现完整记录的 authority-free canonical codec 与 Kernel 单向投影。它不完成死亡交付。Native21、现有 opcode、PM server、原 reclaim driver、容量、private proof constructor 保持原合同；B/D、PM长期custody、完整journal后exact ACK及Assembler真实持久消费仍是紧随后继。

计划产品文件：Shared 新 `completion_record.rs` 与 lib 导出；Kernel 新同名模块与 lib 私有注册；原 genuine transfer、boot issuer capacity 与Device测试各追加一处 observation 断言。Device支路使用真实Device authority receipt配原ledger身份fixture，仅验投影，不冒充该Process物理finalizer联合成功。使用原公开输入689份，加两新源的不存在前像共691项；before receipt SHA256 `833af8c5a5b5142812d0467587a02c06fc705b21a786434feaa414114f71c591`。证据根 `target/evidence/m1-20261018/completion-observation-v1/`。不读取私钥、opaque Source、raw disk或private handoff。

Shared已有 `ReceivedCallerIdentity` 含 issuer/revision，不能由原 `BoundExecutionContext` 无损生成；`FaultIdentity` 仅slot/generation，不能表示32种可选附件的kind。采用最小 `CompletionObjectIdentity { kind, slot, generation }` 观察DTO，不将全局对象身份压成local RawHandle。解码返回普通数据，不能构造Kernel reclaim proof或receipt。Kernel投影只借原 `CompletionRecord` 与现有getter，usize转u64使用checked conversion。

## Canonical v1，1280 bytes

全部整数little endian；header magic为 `SOSCOMP1`，revision=1，length=1280。Object占12B：kind u16、reserved u16=0、slot u32、generation u32非零。Process/exit占20B（Object12 + 非零exit u64）。Option的presence u32只能0/1，None的整个payload必须全零。所有余留padding必须零。附件保留原32个槽、None空洞与count，不能压紧或只写digest。三种AS details固定112B；不按Rust repr/padding序列化。TableRef的pool identity只投影为最终历史字段；当前未注册trap，Native21没有公开该pool identity，未来真实read接口需同步澄清vm.rs旧ABI注释。Digest允许全零，codec不宣称验证物理关闭真实性。

| 绝对范围（左闭右开） | 内容与顺序 |
| --- | --- |
| 0..16 | magic8 / revision u32 / length u32 |
| 16..36 | completion process/exit |
| 36..80 | Term process/exit20 / cause u32 / actor u32 / status u64 / lifecycle epoch u64 |
| 80..92 | Term AS Option：present u32 / slot u32 / generation u32 |
| 92..148 | context Option：present u32 / ReceivedSubjectKind u32 / subject id u64 / subject generation u64 / workspace u64 / workspace generation u32 / package instance u64 / Process Object12；User=id+0，BootRoot=role+bootgeneration，System=packageinstance+assembly |
| 148..152 | attachment_count u32，最大32且等于Some数量 |
| 152..664 | 32个Option<Object>，各present u32 + Object12 |
| 664..696 | Finalized process/exit20 / threads released u32（原u8） / handles closed u64（原usize） |
| 696..784 | Handle closure process/exit20 / pre snapshot32 / post snapshot32 / closed count u32 |
| 784..796 | AS kind u32（1 Published/2 Unpublished/3 Ordinary） / outcome u32（1 Reclaimed/2 Retired） / next generation u32（Retired=0） |
| 796..828 | closure digest32 |
| 828..892 | process/exit20 / lifecycle epoch u64 / AS slot+generation8 / previous generation u32 / asid u16 / root index u16 / root generation u32 / root GPA u64 / target harts u64 |
| 892..1084 | initial-layout/page-set/disposition/vm-leaf/resident-detach/scrubbed六个digest，各32B |
| 1084..1108 | leaf/unique-page/scrub-page/retained-page/remaining-attachment/remaining-owner六个u32 |
| 1108..1220 | details112：Published=ThreadKey8/pending u32/thread-set32/current-view-count u32/current-view32/release32；Unpublished=bootgeneration u64/rootindex u32/role u64/lease32/lease-count u32/fault32/released-borrow u32/zero20；Ordinary=Permit Object12/LA Object12/launch u64/lease32/lease-count u32/fault32/zero12 |
| 1220..1244 | IPC Option：present u32 / process+exit20 |
| 1244..1272 | Device Option：present u32 / driver+exit20 / device-count u32 |
| 1272..1280 | zero8 |

Cause固定1 ExitDeclared、2 StartFailed、3 InitializationFailed、4 Fault、5 Killed；Actor固定1 ProcessSelf、2 Kernel、3 AuthorizedController。观察中重复的process/exit必须一致；context中的Process也必须一致。非零ID与subject基本shape按原wrapper约束核对，不将digest/count或root identity解释为可消费authority。

## 验收计划

- Shared完整lib原名单，新增全字段distinct的独立绝对offset oracle、三种details与subject/Option/32稀疏附件、tag/absence/reserved/尾部/截短/超长负向；不能只有encode/decode互证。
- Kernel完整default/formal-m1 lib，原genuine Published与Ordinary rollback completion实际投影；原Boot Unpublished原构造链联验或明确独立测试来源。可选IPC/Device原minted receipt只作投影联验，不借此签真实transport。
- checked usize固定宽度转换、输入验证失败output不变；无Kernel逆向proof constructor。
- Shared与Kernel RV64检查；本片尚无正式caller，只签codec局部编译/数据合同，不继承实际PM-current、全机器成本、Guest或M1门。
- 保持原ignored、测试容量与roster；完成后保存actual libtest和依赖元数据，双次lsof只清本轮owned Cargo目录，commit并push。

后继Discover冻结要求：一次只看确切物理槽，固定循环nextcursor；Unknown保同一call/cursor并禁止ACK/Coord Close/另Discover/新Start，cached优先于新issue；known表满零效果允许继续扫描已有cap目标，不永久卡低槽。membership须同时核实际ledger与context，完整WorkspaceGeneration；完成后靠原kernel-minted tombstone不依赖已退役MC。此合同尚未在本片实现/验收。active per-target progress复用原target-root inactive与finalizer current不属target条件，必须有same Runtime真实PM联验。Journal满不ACK、不覆盖，标代不健康；PM死亡整代退出；Assembler真实持久consume仍待接入。

## 实现与同源执行结果

7源变更、684份公开输入未变。`source-final-v1.json` 116346B SHA256 `6843d254709e26fd0d0f4c848c37443288f7b6e94c4b6c560678524c9eaf5ba4`；7源完整patch60023B SHA256 `df63fe7ae3c5bdc5cb85d4acc16d1f9affc238868a5eae60d961da38906c24dc`。`final-source-join-v1.json` 27945B SHA256 `10a39bcae93db7fa465ee9e6f4ef3c11fd7923913142cb643bf86fec45253d77` 联结全部5命令：执行前后691输入逐项相同，保留actual libtest/rmeta59份并逐项核hash，全部RC0。

| 命令 | pass / failed / ignored / filtered | receipt SHA256 |
| --- | --- | --- |
| Shared default完整package（lib330） | 444 / 0 / 0 / 0 | `9b970f68989979e9aa254b6b367b83213eb18f50c95ff8d0c79d2ca50b58f8a3` |
| Shared all-features完整package（lib525） | 689 / 0 / 0 / 0 | `2fc5c8f5f6fc9d88b536af0916851f6a75efe877588239795133a491ee81480a` |
| Kernel default完整lib | 1174 / 0 / 4 / 0 | `e6d4ce7c1c3ff2393b176e479f73c20934edb25590674514dc52a82f30307886` |
| Kernel formal-m1完整lib | 1555 / 0 / 5 / 0 | `22d75f7bc770152d5d71b29765f84152f33eae19946d1b546ae88b16466c0ac8` |
| Kernel formal-m1 RV64 check，含Shared | RC0，无执行 | 见join内rv64-kernel-v1 |

Host使用stable/offline/locked、jobs2、incremental0、test debug0与原32MiB测试栈；RV64使用固定nightly-2026-07-20及原target/build-std。没有过滤。roster-comparison-v1.json SHA256 `06432e6ee325342145d1d9018d5d63217540be909a5646d99524fa70e8f85b5b` 核原Shared完整439/684名单仅新增5项，Kernel含原ignored的1178/1560名单完全相同，未改测试容量。

Shared的Published与两rollback均用独立绝对offset/literal oracle核全部字段，另验三subject、Option全零、32槽全满/空/稀疏、截短/超长/坏tag/reserved/padding/重复identity及失败不改输出。User/BootRoot的Shared测试为roundtrip，不宣称每个identity比较均有独立负例；稀疏附件只是数据合同，原Kernel生产snapshot仍按Some前缀采集。本片没有新增执行形态。

Kernel的独立绝对offset oracle从原record getter组装期望bytes，不调用Shared DTO encoder；由原genuine transfer两路Published/Ordinary finalization和原boot issuer capacity的Unpublished finalization触发，同时核坏record身份输入不改输出。Device来自原Device测试真实finish_driver_revoke receipt，置于原ledger身份fixture只验driver/exit/count投影，不代表同一Process的Device transport/物理finalizer整链。原converter没有反向private proof constructor、ACK或状态修改；没有增加公开private getter。

全部gate结束后核59份actual工件，保726项依赖/指纹元数据；两次lsof确认无打开文件，只删除本轮owned `target/m1-f2-host` 和 `target/m1-f2-kernel`。allocated毛移除519766016B，非保留证据后的净增量；cleanup receipt234824B SHA256 `c17768c65846d19c09251bea244dee2d138dda7663de80d178b8ba8961212ce3`。尚无生产caller，未把本片lib check解释为PM-current、全机器stack/BSS/53门或Guest证据。父completion ACK、active progress、journal/drain和M1仍开放。
