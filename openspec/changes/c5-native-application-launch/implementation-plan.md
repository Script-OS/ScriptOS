# Implementation Plan: 普通SYSTEM与用户Native启动

> 状态：DESIGN HANDOFF READY / bounded F1 common kernel/wire identity 与机器批准 Boot SYSTEM issuer 已交付。已提交 Assembly 的本代 runtime target 与生产 op2 consumer 已按有限 2.1x 交付；普通 NamespaceHandle、MM Prepared 和 ordinary guest launch 仍未实现，完整 F1/F5 仍开放。本文件是umbrella plan的逐片展开，不是第二份进度账本；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## 2026-10-14 主代理架构控制与逐项 review 处置

本节展开 umbrella plan §2 的 `C5-FIRST-USER-ACTIVATION`，不另建任务账本。
主代理负责共同 authority/版本、容量裁决、产品实现、源冻结和证据范围；子代理承担
有明确边界的测试、资源准备和只读审查。2026-10-15 Root已将Native19/MC7/WMG9、
16MiB profile的N已验证产品闭包合回主工作区；687个编译输入与冻结N逐项相同
（`8843be430d7fa43765034d44c2fbe9444a3d75d75d2d22442f31c7fdcf57850e`）。
实际206个产品/接口/fixture差异整体合入，原主线OpenSpec、独立tasks/三review及架构文档
保持合入前原字节，原被覆盖产品已备份。见 `target/evidence/m1-20261015/n-primary-promotion-v2/result.json`。
历史Native17/14MiB、F Native18及G–N冻结产物仍各自保留，不将代际或schema混用。
本次交付是完整输入/Source转交后单页Stack mapped Building及取消收尾，尚无完整loader/Prepared/Start。

当前共同架构：启动权只来自本地已批准 SYSTEM assembler 的 scoped LA；MM 独立重建完整
catalog/current trust/selection/target，并保留实际 Source。kernel 原 retained creator 是 AS
与物理终态的唯一 owner；MM 原 operation 是输入、Source custody 和业务 ACK 的唯一 owner。
Header、四种 chunk、SourceMove、Finalize 共七 phase 使用实际 Reply/Invocation 与双附件验证；
未知 Move 不能重试或退款，首次同步 Validate 的非 canonical 结果沿 MM fatal/D90。
assembler seed 死亡不自动杀死已独立存活的 MM；MM 必须公平查询每个未 ACK key 并完成真实收尾。
不增加第二 launch、cleanup journal、兼容 decoder 或身份权威。

**容量裁决**：原 producer A 的十三根编译 RC0，但 SYSTEM `v/p/r=3943/3396/3925`
超过原 `4096/3584/3584` 的 resident 门，`prepare-kernels` RC1。该失败保留于
`target/evidence/m1-20261014/native18-joint-machine-a`，未产生可验收的新全机 manifest/source/Guest。
MM 的实际 2MiB 私有 BootWired heap 不是重复计费；普通 variant 没有增加 registry enum 尺寸。
主代理选择新 Native18 M1 build profile：原14MiB + 新 MM 的2MiB = **16MiB/4096 resident slots**，
machine-policy epoch 7→8；workspace virtual4096、Preserve3584、单根各1024、服务/栈配额保持。
这里的逻辑 resident4096 是 M1 workspace 专用批准输入；原 C4 `SYSTEM_MEMORY_POLICY` 的3584
逻辑配额保持独立。后续review发现全局改该配额会破坏旧公共 `manifest()`、integration与formal-c3
调用的一致性，主代理撤回该全局改动，使用 typed `M1_WORKSPACE_MEMORY_LIMITS` 在原 M1 producer
的两 local memory policies 显式投影。M1 policy 的实际4096/3584/4096内容不变；生产 equality 不放宽，
不以期待公共入口panic的测试或历史helper/另一个writer路径遮住问题。
这是编译前的新 profile，不是运行期扩池，也不放宽原比较器。每 local extent 7→8、动态 GPA
起点 `0xC5000000`→`0xC5200000`，两 workspace 的实际物理账、MM/kernel/HS 元数据、
G-stage/layout、VS leaf、page-table/shootdown、Native 栈和 restore 必须全部重新验证。
不压缩 allocator/削减已有服务来迎合旧数字，不凭 Host 测试缩小 MM heap。

原 codec 公式 `W=38+22R+55O+27P+19B`，新 schema ceiling 为120454 words/963632 bytes；
transport 为 `ceil(8W/4096)`，必须与 semantic P 一起满足 `P+T<=min(4096,4096)`。
独立4096叶和240页 page-table pool不扩大。P4096 能单独编码，不意味着加236 transport页也能准入。
B实际MM单根静态v/p/r=965/821/963，SYSTEM3963/3416/3945在新批准额内；其原prepared摘要
绑定与实际RootImage reader有独立复核，见 `os-review-native18-b-mm-20261014/result.json`。
这不是 allocator/完整checker heap 共存峰值，也不代签运行时压力。

| Review | 主代理处置与有限证据 | 仍须验收 |
| --- | --- | --- |
| C01：16 creator slots 被 live LA 占满 | 保持16槽；仅真实 LA generation 退休且后继成功准入后回收最老 ACK prefix。原 primitive/MemoryControl Host 回归通过。 | 当前 one-shot launch 的真实 terminal→Source/LA Close；只有实际交付 retry 后才要求连续超过16次，不扩大槽。 |
| C02：多 caller prefix 饥饿 | 当前批准每 VM 一个 assembler/MM，不新增多 caller cleanup owner；泛化问题明确保留。 | 不将该 Host 限定解释成通用公平性。 |
| MM heap import：foreign AS 同 GVA、FullyMapped committed=0 | parser/stage 按 MM root+AS 后查 GVA；保留实际零 committed 语义，2MiB RW+NX heap 与控制数据分离。 | 新整机布局、MM heap 实际共存峰值。 |
| P01：已知 Validate 拒绝不能退休 | 保留原 no-creator 拒绝 barrier，真实后继原子准入后退休。 | 实际 consumer/Guest 失败收尾。 |
| P02：ACK 掩盖后续未知 Source Close | rejected tail 的未知 Close 保持 pending；ACK 不销毁其 custody。 | 真实 Source Close/业务 ACK 联合路径。 |
| P03：key0 Query wire 与前端已知失败收尾 | 改为实际 Query Reply/full selectors；Header 已知失败沿 Query→原 key→Cancel，不伪造 NoCreator。SDK 未 Start 退休有独立证据。见 `os-review-consumer-recovery-fix-20261014/result.json`。 | 丢失 reply 的真实 MM 已存 key 场景。 |
| P04：Header 分配失败先退休旧 operation | 全部输入 Vec reservation 成功后才原子提交 successor；旧 ACK/refusal/unknown 与 highwater 保留。 | 实际有限 heap 分配压力与 fatal/D90。 |
| P05：仅 Header 授权、双 Borrow/SourceMove Receive 不通 | 七 phase exact policy；prepare/expiry/preview/abort/revalidate/commit 共用真实附件数与顺序。正式 bounded Receive 12项、default10项原件分别为 `target/evidence/joint-resume/kernel-bounded-receive-tests.log`、`kernel-bounded-receive-c3-compat-tests.log`，10个选定 kernel 输入的摘要见同目录 `ordinary-kernel-source-hashes.json`。独立实际 Move/四chunk 与 publication 两阶段分别见 `os-review-bounded-receive-final-20261014/result.json`、`os-review-receive-publication-20261014/result.json`。 | actual 新9根 manifest 上的七 phase 认证、连续 MM pipeline；Host Source birth seam 不代签 Package/PTE。 |
| P06：拒绝 tail 丢失旧 A / 新 B custody | 收到的引用连续计数；所有 tail Move 拒绝并关闭，未知 A 不被 B 的已知关闭覆盖。 | 真实交付与 owner 死亡联合收尾。 |
| P07：chunk Start 前到期 | 仅 exact 未 Start operation 可 SDK 退休；释放真实 Snapshot 后以原 held key Cancel。Runtime70项通过，独立 recovery review 接纳有限场景。 | Guest deadline/关闭验证。 |
| Entropy budget0 被错误视为 Snapshot | 限定 ordinary dispatch，原 EntropyFill bulk budget0 语义保留。 | 新整机 Entropy/Ready 回归。 |
| MM rule-set 超16、pool误算 | MM per-set22；原 pooled kernel storage256，分别核验。NORMAL 保留原5ops，SYSTEM独立8ops，移除别名。Shared完整552项通过。 | 新两 VM profile/实际 publication。 |
| emitter ordinary_phase 格式、SYSTEM ordinal gate | 原 emitter 重生并逐字核验；SYSTEM assembler gate 用实际 ordinal8/role11，拒绝旧 ordinal10。 | 新 actual 七 phase auth 与 source 冻结。 |
| Reserved key 公平查询遗漏 | MM 扫描所有 held key且未ACK，包括无 Source Reserved；live Query 零副作用，真正死亡/expiry 才 Cancel/Close/ACK。见 `os-review-seed-scan-fix-20261014/result.json`。 | MM survivor/seed death Guest。 |
| 首次 key0 unknown 可恢复性 | 静态可达性重新审计：同步 Native Validate 非 canonical 结果 fatal MM；分布式 Header reply 丢失时 MM 已保留 key。review 只撤回当前正常存活 key0unknown 可恢复前提，历史 WrongPhase 分支记录保留。 | MM fatal D90 真实收尾，不伪造 key0 authority。 |
| fits_vocabulary(13) 判读 | review 已撤回：13是旧 profile limit 参数，不代表每行含 op>13。保留原 API 门。 | 无新增实现项。 |
| 公共 fixtures 仍用 Absent MM startup、roster/golden 漂移 | 原 C3/C4 builders 显式完整 catalog/trust/selection；test-only roster 在 builder 前批准，原生产 validator 不放宽。default/c4 packaging 各198通过/22 ignored。 | actual machine 完整 producer，不继承 synthetic fixture 结果。 |
| 13根 provenance 与驻留超预算 | 真实根 receipts/2MiB heap核对完成；明确 A 整机失败，选择新16MiB profile 后重新独立生产。见 `os-review-native18-mm-receipts-20261014/root-footprint/result.json`。 | B 全20-call、13根预算、两 kernel/HS/Native 栈、Guest。 |
| B完整source第三MM窗口批准遗漏 | B十三根与两kernel/原容量门RC0，complete-source RC1 ApprovalMismatch。实际root8/key3的所有通用条件为真，唯一旧 `!MM interface` 条件为假。新增严格SYSTEM Assembler专用case；actual B十三ELF的profile/形状叶检查正/负执行1PASS，含NORMAL两窗口形状与拒绝第三窗口；该叶门没有执行NORMAL kernel consumer，后续C才定位并修复其两peer窗口拒绝。见 `target/evidence/m1-20261014/assembler-third-approval-review/result.json`。 | 新冻结C完整producer/source/HS/栈/Guest，不能补签B。 |
| 16MiB全局逻辑配额破坏非test公共manifest | review的原machine_provenance integration实际RC101证明公共入口失配。主代理改用M1专用typed workspace limits，恢复旧C4 logical3584及生产强 equality；撤回历史helper/另writer绕路与预期production panic测试。完整default/c4各199通过/23 ignored，原nonignored integration两项通过；CLI摘要/实际构造同源。见 `target/evidence/m1-20261014/m1-workspace-policy-review-resolution.json`。 | C完整producer冻结与动态manifest/source批准；旧C4不能代签新Native18。 |
| 容量依赖与架构陈旧值 | 保留 semantic+transport 原门；区分 resident/Preserve/leaf；更新四处权威文档并重新审计派生容量。见 `os-review-capacity-dependencies-20261014/result.json`。 | 实施后的布局/双 workspace 物理账和失败边界。 |
| 全 kernel Host 与 sort closure | formal-m1 Host1367通过/5 ignored；原 sort 类型/递归预算不改，调用方全文件 pins 经审计，verifier11项通过。 | source-caller-host 七 phase、新容量后的重新 pin 审计和实际 Native13 调用图/栈。 |
| HS归档harness及Host证据范围 | 原harness恢复有可核Git来源，但当前依赖/stub/API不匹配，未执行成九个失败测试；不修改产品去适配过时模型。Host1367及六份完成日志只证明各自有限执行，不含同次完整transitive source绑定。见 `os-review-hs-harness-b-progress-20261014/result.json`、`os-review-resident16-host-coverage-20261014/result.json`。 | 当前原HS Native布局/栈、实际双workspace Guest；旧Host模型不代签。 |
| 策略分离后原ignored M1测试仍取旧C4配额 | CLI实际路径及第三窗口叶已显式取M1配额；review另指出三个M1环境测试helper仍继承旧resident3584。不把199通过/23 ignored解释成这些门通过。C已冻结686输入，先保留原运行；后续只修原M1 test helper，在独立Host范围执行原actual ELF/source门并记录新摘要。 | 三helper的M1专用额度、原actual13ELF/source环境测试；不修改根额度或期望、不能声称原C同次输入执行这些测试。 |
| C真实Ready前第三MM窗口消费端拒绝 | C原20calls均RC0，自动Native门因PATH缺已有rg而RC1/未执行；独立原Native13复跑RC0，686输入前后全等。实际caller首次在materializer报root8窗口拒绝，独立全9测试亦在Ready前拒绝。已补原BootGeneration严格SYSTEM三窗口消费case，保留通用MM排除。实际C source/manifest sequence10在修复后的完整9 caller模块全部通过，见 `source-caller-host-native18-c-sequence10-windows-fixed.log`。 | 新D sequence11同次producer/自动Native门/原completed、D caller与真实Guest；修复后Host不是C旧Native执行。 |
| ordinary observer允许PhysicalClosed后回退 | 独立原fixture仅改同key Cancel phase5→4即错误接纳。reducer现在锁定首次actual PhysicalClosed，后续同key Query/Cancel/ACK必须保持5；原七个false acceptance保留为红控制，修复后32测试RC0/default observer字节相同。见 `ordinary-observer-terminal-monotonic-20261014/receipt.json`。 | 真实Guest trace，仍不证明alias对象身份或退款账；无产品回退事实。 |
| actual C NORMAL两peer窗口也被消费端拒绝 | 已补NORMAL root3严格两窗口case，保留原authenticated NORMAL source、signed peer operation subset、local MM五ops及第三窗口拒绝。实际C13ELF/2kernel两侧原语义门1PASS，含SYSTEM15 profile/9 route与NORMAL8 profile/5 peer route漂移；BootGeneration模块118通过/3 ignored。见 `boot-generation-system-normal-windows-c-final.log` 与 `boot-generation-system-normal-windows-host-module.log`。 | D同次生产门与双VM实际Guest；当前原Host signer/receipt不声称C Native执行。 |
| D完整producer不覆盖kernel/HS全部静态门 | D原20calls及自动Native13均RC0，原completed自行生成，686输入全等；实际最低startup SYSTEM3963/3416/3945、NORMAL1658/1363/1650在原批准额内。见 `native18-joint-machine-d-result.json`。原script580–2456精确提取门：两kernel的51 runtime roots均通过，但bootstrap SYSTEM66256、NORMAL66112均>65536，故RC1且restore-prefix/后续汇编门未执行。HS原128KiB门与13负例通过（123552/131072）。见 `d-original-kernel-hs-static/summary.json`。D实际source/manifest sequence11的完整9 caller Host通过，仍不抵消Native失败。 | 保留65536预算，复用原abort/close scratch消除巨大临时数组，重新完整原两kernel静态门；未启动Guest，Native13或HS/Host成功不能抵消kernel失败。 |
| E最小scratch修复与实际完整静态门 | 原abort临时两数组改借已有materializer unmaps/window retirements，原互斥assert及完整prefix preflight不变，失败逆序撤回。formal Host1368/default1148通过，focused2通过；E原20calls/Native13RC0，原两kernel53+完整汇编RC0：SYS65344/NORMAL65200，abort frame42048→544；HS123552/131072及13负例通过。E actual caller9通过。见 `native18-joint-machine-e-result.json`、`e-original-kernel-hs-static/actual-stack-summary.json`、`source-caller-host-native18-e-sequence12.log`。 | 这是bootstrap资源债务的有限关闭，不关闭真实Guest/3a、F1/F2/M1。 |
| E真实Guest protected-store启动拒绝 | 原严格SYSTEM9和ordinary observer均实际FAIL/输入稳定/零events，HS停在protected-store，未到kernel/Ready/MM。原Shared reader对E seed及两失败盘slot/payload/同manifest策略通过；两盘InFlight写入不独自证明FLUSH。Root只读原E ELF硬断点实际确认commit返回后进入payload，完整10907904 bytes读取/验证、quiesce begin与VirtIO reset成功，finish返回InterruptClosureFailed。实际PLIC source1/pending0x2、threshold7、临时priority1，原claim返回0；decision hart/global SIE/device IRQ/全部enable均符合原前置条件。[官方QEMU实现](https://github.com/qemu/qemu/blob/v10.1.5/hw/intc/sifive_plic.c)的claim选择受threshold；[PLIC规范](https://github.com/riscv/riscv-plic-spec/blob/master/riscv-plic.adoc#7-interrupt-claim-process)规定claim独立于threshold，原Host mock按规范建模，未覆盖该QEMU差异。见 `strict-system9-e/receipt.json`、`ordinary-source-cancel-e/receipt.json`、`e-protected-store-quiesce-gdb`、`e-protected-store-irq-gdb`。 | 已定位具体拒绝条件，原owner最小threshold保存/临时0/完整恢复及临时/恢复readback已实现；精确原closure carrier8项、VirtIO core11项、RV64 HS编译RC0，原crate Host编译前RC101保留，见 `e-protected-store-diagnosis/irq-fix-final-receipt.json`。F sequence13原20calls/自动Native13均RC0、686输入与completed全等；原完整kernel/HS静态门已RC0，actual九caller Host9/0（710.138秒，逐项执行）且全部686输入前后稳定；两独立Guest运行中，终态仍须验收，不能归MM phase、篡改raw或放宽observer/签名/策略。 |
| 第四PLIC诊断的证据绑定范围 | 逐一核四BP原E ELF地址；原claim结果只读CPU寄存器，没有重读有副作用的claim MMIO。receipt仅绑定seed raw、原HS ELF和GDB模板三文件，支持本次拒绝路径，不代表完整工具/firmware/transitive源冻结。 | 新F原strict Guest必须重新绑定完整运行输入；诊断不能代签FLUSH、IRQ完整门或Guest PASS。 |
| QEMU专项mock影响原runtime quiesce语义 | 独立静态review指出默认threshold-sensitive会影响两个既有runtime quiesce测试；主代理限定默认保留规范的threshold-independent模型，新bootstrap专项显式跑两语义。 | 不改旧runtime产品、断言或ignore；原cargo hivebase Host先因sbi-rt RISC-V asm在x86编译前RC101，不能宣称已执行测试失败。修复后原closure精确提取8项通过，但未执行两个原runtime quiesce tests，默认模型和其断言保持原语义。 |
| F2目标私有页write授权缺口 | 原gateway Write/Read只接受CacheResident，anonymous materialization要求原CommittedAnonymousPage。主代理接纳原owner审计：在retained creator/key/target charge内补受限typed backing桥，复用resident/VM/PTE事务并正式统一wire hard cut。见 `f2-next-original-owner-readonly-audit.json`。 | 这是只读selected-source审计，不是实现；当前先验收新F启动/Source cancel，再交付mapped Building取消，不复用immutable Source权限或匿名op7。 |
| closure carrier抽取范围歧义 | Root复算发现首receipt的line range与strip规则不精确；已改为0-based exact byte offsets，不做strip/normalize，七段SHA及carrier逐字节重建原测试方法，Root verifier RC0。 | 该carrier8项只签原closure方法，不升级为完整hivebase crate、runtime quiesce、Native或Guest；首次missing-extern编译失败保留。 |
| F新同源producer与追加静态门范围 | F sequence13原20calls/Native13RC0、原completed生成、686输入前后全等。13根ELF/双kernel与E字节相同；HS989040B，较E增加80B，Source/raw独立gen13签入。见 `native18-joint-machine-f-result.json`。追加门首轮因外部runner遗漏输出目录，双kernel在redirect前RC1、未执行53门；首轮失败保留。独立attempt2修正输出目录后两kernel53+完整汇编均RC0（65344/65200，runtime max238512，restore0），HS123552/131072及13负例RC0；新PLICclosure frame16。见 `f-original-kernel-hs-static/attempts-summary.json`、`attempt2/actual-stack-summary.json`。 | F实际九caller9/0且686输入稳定，见 `source-caller-host-native18-f-sequence13-receipt.json`；两独立Guest终态仍待，Host/静态PASS不代签Source cancel或F2。 |
| F2提案混淆输入Source与物化后image | 主代理撤回子代理“完整loader全Private”与“ReadBorrowed只能等于raw ELF输入页”的建议。原object_policy规定SealedImage→SealedPackage/ReadBorrowed，PrivateImage/ZeroedPrivate→Anonymous/Private，Stack→Stack/Private；原lifecycle执行gate另要求content_sealed。readonly relocation输出需真实backing初始化/撤写/seal与owner/lease lineage，不能冒充输入Package Source。见 `f2-plan-callback-share-correction.json`。 | 首mapped Building取消可只验Private stack，不关闭完整loader/D130；新的sealed输出typed binding仍须明确，不能直接复用Package-authenticated Source factory请求。 |
| E拒绝路径不能归为本轮IO源码回归 | 独立review核E的46项HiveBase/VirtIO/Cargo源与先前Native17 Guest冻结哈希相同；Root据此保留既有PLIC路径在当前实际pending/threshold条件下暴露的归因，不归新MM phase或新quiesce源码变化。 | F已实际越过protected-store进入kernel并有canonical Ready，但完整两Guest终态/输入闭环仍未签。 |
| F原producer/静态门独立复核与派生ceiling误记 | 独立review及父核1221个文件hash吻合，Root已核result SHA `cb917357cdf953bdb1ab0613e580168f245032dd834cbfc4eeb78e58323035bc`。原runtime实际ceiling为507904；旧派生报告262144仅作元数据更正，旧报告保留，未改预算/门或另开重复门。见 `target/evidence/os-review-native18-f-producer-20261015/result.json`、`os-review-resume-20261014/f-native-producer-kernel-parent-check.json`。 | Guest两scope各自终态/输入闭环仍待；本review不代签ordinary/F1/F2或缩小M1。 |
| F ordinary原Snapshot读取观测失败 | 原ordinary F在9组canonical Ready后GDB读取userVA `0xa5619600`报MemoryError，1743.929秒、未timeout、inputs_stable、GDB1/QEMU0；原20events/receipt FAIL保留，不归MM业务拒绝。Root已按原uaccess真实入口/成功点改为只读kernel output并保留Snapshot reply/PC+4门、35项Host通过，默认observer逐字不变。新observer首次专用库环境遗漏RC2、未启动Guest；补环境后一次只到placement即runtime opcode过早校验FAIL，保留独立原件，相同校验已移至第九Ready实际restore之后首个capability hook；35项Host再次通过，fresh `ordinary-source-cancel-f-uaccess2`在原1800秒门运行。 | 修复仅Python观测层，不在F原686 compiled projection；须同F fresh raw/新scope实际ordinary终态，静态SUM条件不冒作旧现场CSR/PTE证据。 |


| F严格SYSTEM9独立终态 | 原F严格Guest实际PASS，798.181秒、GDB0/QEMU0、21events、inputs_stable；9组canonical request/reply及原frame PC+4、额外restore与finish。独立strict报告SHA `22d23f84…fa8`及814文件父核同源，原E失败保留。 | 仅关闭本次PLIC启动拒绝的有限P1；ordinary Source cancel、NORMAL、F2和M1仍开放。 |
| observer修正时点与证据拆分（独立报告 `acee096019b78de9b9cb413c9ab24a22c98eef106ea8b639e1c87531e37f017d`） | Root逐diff复核同一20-byte成功copy opcode校验仅延后至实际kernel运行；原Snapshot成功、Buffer/exact byteCount、PC+4均保留。父36文件/default与两个reducer AST核对；预检RC2、过早opcode实际RC1均独立保留。 | `c462…`修复driver的新actual Guest完整终态尚待，35 Host不代签P2。 |
| F2中间prepared取消缺口（独立owner-1 `e39c384d48ed435041303c415dc5c743587eb8c3e724d00f5d59c9a4d93549bd`） | 接纳精确链：prepared mapping/leaf阻D130，Mapped-only release不能收尾，fresh LA过期可落此状态。Root裁决原retained state内typed never-published abort；原Prepare exact replay只为终止，Prepared→Abort、Committed→Release，Stale不证明absence，未知保持原key/phase；私有gateway receipt确认后才逆撤local tokens/views。 | 原owner有限Host4项通过；真实HS跨owner、原dispatcher取消/expiry/MM death接线及新Native仍需验证。不得将未接线快照报部署回归。 |
| F2两HS ID被后续producer越过（owner-1及owner-2 `d56df757fd697de3fdff35ea2508e7160395a71498e1aa74a362587679ca951c`） | Root已亲自把5个原准入点统一到 `namespace_prepare_pending()`：ordinary、两个Source birth、NoOwner消费、anonymous新Prepare，读原三owner状态，无新journal；exact replay在gate前。独立owner-2确认18个旧方法与cleanup语义保持。 | 当前只有原ordinary fixture的pending阻断/Mapped后精确next-ID断言；必须实际三向admission交错且计数无变化，不能只验helper。 |
| F2新内联state与HS tombstone退休 | 新16项内联state改变原存储事实，Root要求新BSS/两kernel原53及65536栈预算实测，不能继承F的192B bootstrap余量。Root另裁决：Unmapped终止后原HS ACK再forget，Mapped PhysicalClosed后原HS ACK再creator业务ACK，避免丢request耗尽journal。 | ACK未知保留原state/同request，接线/负项/新Native均待，不扩大预算或保留第二日志。 |


| HS终态/absence合同独立复核（`aedf9998c234039f53c3f59dd86a66e59b28bdbed6eb49aa79d9a9f112d44ce5`） | Root保留原wire，不以Observe/Stale/ACK冒充释放；Prepared→Abort、域关闭Committed→Release，先确认终态再ACK。原Prepare exact lookup在capacity之前，故仅认证ResourceExhausted可在unknown后证明absence；新增私有Gateway receipt `state=None`表达该事实，不伪造terminal enum，其他phase拒绝。原5专项与formal-m11375/0/5通过。 | 这些Host fixture没有执行真实HS mutation后丢reply的一体链；三向实际准入、生产接线及新Native门仍待。 |
| Native19/MC7硬切及独立golden连锁 | Root确定同批major19/MC7；两独立golden仅ABI字节18→19，先独立复现旧topology与Ready前像，再仅改14个ABI字段/两个MC字段生成新摘要。Shared完整651/0，default319/0，c4 lib466/0，原失败日志保留。见 `native19-wire-result.json`。 | 仅mapped候选，F仍Native18且686输入不变；不把Host或规范登记称为新Native ELF/Guest。 |
| Root实际Runtime/原MM pager接线 | Root已接action6原MM grant/descriptor，HS每步前后freshnow重查current MM/LA/Endpoint grant，Building AS仅来自原creator；复用原Ready/provider校验，不伪造target StartFact。显式Cancel、到期Query、MM死亡共用原取消路径；PhysicalClosed后HS二ACK与原creatorACK门已接。absence版原RV64 `cargo check` RC0，见 `f2-root-runtime-rv64-check-absence.log`。 | 代码typecheck不代签硬件PTE/zero/scrub、过期时序或原Native栈预算；实际MM consumer和原完整生产门待。 |
| Root有限MM选址政策与新Guest reducer | 首Stack仅Private/RW+NX1页/双guard各1，MM原布局器在 `[4096,1<<38)` 独立选址，排除null；显式quality0 DegradedNoEntropy、实际AS域分离且只存一次，无ASLR声明/随机失败fallback。新mapped reducer exact19且必须actual action6成功/同key-AS/一页双guard后才能取消终态；36 Host通过，旧monotonic负项仍保留。 | 原ordinary F新Guest仍独立运行，Native19无Guest结论；完整loader、真实entropy/Prepared/Start/ReadBorrowed义务保持开放。 |


| F普通uaccess2实际超时及独立终态（`f638dc58f5ead261f993e7db10b37444043defed8312fbb6f05dcb3d6fb1f566`） | 原outer RC124，1800.2455秒，timed_out=true；19events仅placement+九canonical Ready，零ordinary/failure/finish。GDB RC为null，QEMU0来自finally清理；reducer因timeout未执行，`verdict_error:null`不算PASS。Root保留原1800门限及receipt SHA `cee6d31d7030fc348afb952eb4fae693a33e1cc678667deef0261e02be1d985c`；686源/67+4+3运行输入终态稳定。 | P2开放，当前无post-nine PC/callback/copy现场，不能归产品或observer根因。先作有界原路径定位再决定下一运行，不覆盖失败/不延长旧门。 |
| owner-3/HS同片父审范围（`701ea4d7ef045fb9b89d161714e979db5c1d5f78720e7db36ce57e323acc321b`、`be481f37aa99f95fb81824210bac04db5a850be92c669543ad5e157b899074b6`） | 接纳当时687源与698父hash的有限静态审计及原4pass工具记录，保留E0284、tail+rg RC1及未--locked/未全输入run前后pin范围。该冻结的absence与MM consumer未接属当时事实；后续私有absence、三向原入口与MM consumer是新scope，不把旧4pass追绑最新版。 | 新Native19完整producer/实际HS、Native栈及Guest仍待。Abort*Observe真实是exact Prepare恢复意图，Root文档已明确其副作用/终止目的。 |
| 三向原入口与旧owner并存回归 | 原4入口×Mapped baseline/pending/Abort+ACK恢复真实调用通过：新admission pending精确WouldBlock，namespace/句柄/对象/VM/HS计数不变。最强ClosedSource exactReplay保持原AlreadyCompleted+sameid Closed查询；已PreparedAnonymous exactReplay为Prepared/HS0，均在ordinary pending窗口可用。原fixture仅test-only chargeOwner与真实BootRoot context对齐，既有World默认不变，最初StalePermit误baseline失败保留。 | 无新生产registry或测试放宽；这些Host不能代签硬件HS丢reply一体链。 |
| Root审查发现MM死亡提前forget HS ACK | PhysicalClosed仍可能有未知HS ACK。原next-mm-death-key和consume仅按physical terminal会跳过并丢请求；Root要求加原state未ACK投影，死亡选择与forget gate均等待真实ACK，wire仍PhysicalClosed。原lostACK→death仍selected/consume拒绝→同ACK恢复后允许forget回归通过。最终formal-m11377/0/5、default1148/0/4，见 `f2-kernel-*-full-death-ack.log`。 | 新RV64检查及实际Native/BSS/栈门；不继承ACK前测试scope。 |
| 新MM consumer与ABI19签名fixture连锁 | 完整Source→Begin→实际AS单次选址在同plan借用内，action6原Snapshot/TrapCall后保持原Cancel/SourceClose/ACK。新4+原11 ordinary测试15/0、defaultServices332/0，实际July20 Native MM check RC0。Root原corpus A/B真实重生14 self artifacts和3完整source记录全等，closure/notes RC0，仅替换mapped；原99份Native18 fixture先归档，joint不动，见 `native19-paired-content.json`。 | C4Services446/3及packaging193/6暂保留：旧machine catalog仍引用ABI18 package revisions，须原builder重生独立批准binding；未改断言或validator，Native19全机尚未启动。 |


| Native19 wire独立静态复核（`c80676de271452968f60de25d2bac1e650a0e778da731b362ffd1e984b427c11`） | 接纳03:16冻结687源/13docs的有限一致性：exact8word action6→MC7→RV64 dispatcher→MM Snapshot/3word observation；SM5/Entry5、C3与资源政策不变。该快照18个fixture ELF仍ABI18，后73项live变化未审，Root不把新fixture/Host绿追绑旧快照。 | 新687 G原producer/Native13、资源与实际action6 Guest独立验收；Host无全输入run前后pin的范围保持明示。 |
| HS/三向同片复核（`83ce92da3c29cf17f93ff7f9aa4bb835058fc8a3d1e98507ce53d648e898d3cf`） | 接纳原absence phase/history与五入口静态审计。旧片ClosedSource replay错误期望、PhysicalClosed后死亡漏HSACK均由后续原合同测试/Root发现的筛选修复解决，未放宽生产find_creation或将其报最新版未修；原失败保留。 | 原03:16片不升级为最新全部输入结论；新死亡ACK delta及真实Native范围继续分开。 |
| F post-nine有限静态复核（`2873441eef35eb6a71132ad9d7df635c0ca193ce583d31e74aad866df2bd1984`） | ninth ready_reply在arm/return前emit；saved PC+4也早于sret，所以19events不能证明实际续跑或arm完成。静态正常路径无明确必然漏首cap；Root未据此改产品。独立诊断在实际第九restore后发post_nine并取原Source/Snapshot路径阶段，输入/原门保持。 | 有界现场PC、arm后执行或callback positive尚待；零ordinary本身不能归因。 |
| 原HS两完整模块实际Host | 无stub/方法截取，直接编译原frame_ledger.rs与workspace_memory.rs及全部原tests，70/0/0，相关115文件前后稳定；Root已复核carrier与receipt SHA `30b5bf00b4a54f5a55067a5f6c9bdda3ffa223f8a94675a28a8978e214b4a457`。真实journal guard3页、Abort/Release lostreply、capacity absence均执行，原HiveBase整crate SBI RC101保留。 | 只签两模块Host，不等于HiveBase整crate、跨Kernel+HS一体运行、VS scrub或Native。 |
| 原machine catalog/current approval同步及G冻结 | 原graph builder重生两node revision共64字节，独立批准catalog/source/selection四摘要；资源、两Action/两key/epoch1不变。Services C4449/0，Packaging default/C4各完整433/0/27ignored（lib199/0/23）。Root核四文件最终SHA均等收据 `636e48ffce0dee981f631be4ae501f6e3076020e631a1def76e70557b95d1f87`。G sequence14已GO，687输入SHA `69d49b9f570195ea73a2bf1a0ffe85d0d5e5f6b11a8c9aebc9557d540cec6c93`。 | 原二十调用/Native13/追加静态/Guest尚在新scope，ignored不升级为通过；准备文件不是completed。 |

| terminal/ACK 两处 delta 独立复核（`2ac5f69a775d7fe64f1e6c4ebf12e413d4c0adddd2c579404961830bd0adbd76`） | 接纳原4 core文件与1 helper同片、前后稳定的有限复核：ClosedSource exact replay仍AlreadyCompleted/query Closed；PreparedAnonymous replay仍Prepared/HS0；MM death selector与consume必须等待MappedAcknowledged，不新增journal。原7专项与formal1377/default1148日志只按其实际范围接纳。 | 不追绑完整687输入的Host同次执行；G Native与Guest另验。 |
| HS70独立逐方法复核（`1ff072b13ff51e3a5031652378bcbeccdd75154f6d2533cb7fe9862b8d919dfb`） | 原69个方法逐字保持，仅新增1+1+1 guard用例；123 watched输入及父147hash稳定，实际outer `exec-d4c666d0-45e3-4cbc-9c7f-2a0e6113497c` RC0。Root接纳70项实际Host执行。 | 原NoMaterialization/Data/ReleaseData/CacheData doubles仍存在；不代签VS物理scrub、完整HS crate或Kernel+HS联跑。 |
| G完整producer/自动Native13终态 | sequence14实际20原调用与自动13根门均RC0，原completed自行生成；687输入SHA `69d49b9f570195ea73a2bf1a0ffe85d0d5e5f6b11a8c9aebc9557d540cec6c93` 前后全等。Source11059456B SHA `cdb873a5d77e73bdaf98c7133ee45ab813b6eff60cc660bab5e6e8191d02336d`；原completed SHA `cd9e796325b772ce6bef131aec3d08dbdcd4725aa8d7b3ca3ab5efdbfeb87a9d`。 | 仅新G静态生产，不是Guest/Prepared/Start；见 `native19-mapped-machine-g-result.json`。 |
| G追加四原资源门及真实outer引用 | 原两kernel各53项与完整汇编、HS131072/13负例全部RC0且687输入稳定；bootstrap SYS65344/NORMAL65200≤65536，runtime最大241728≤507904，restore0；双kernel BSS各+12288，HS BSS不变、栈123552。真实owner `/root/historical_fixture`，start session31135/chunk5333a9→terminal chunkaf0f74/exit0；脚本内child无独立exec UUID。见 `g-original-kernel-hs-static/outer-tool-reference.json`，未为补引用重跑。 | 独立review可按实际session/chunk及脚本/log SHA核对；不编造UUID，不扩大栈预算，不借F结果代签G。 |
| F有界post-nine真实诊断 | `ordinary-postnine-f-diagnostic/diagnostic-result.json`：实际第九restore后80B Snapshot entry→成功copy→PC+4/status0；240.143秒watchdog中断，26events，55次role11 Source leaf入口，未见232B Header；实际stop PC `0x43a8f000`、ELF offset `0x1d4000` 属原BLAKE3 compress_in_place。总975.802秒/GDB0/inputs稳定，diagnostic outcome BOUNDARY_WITH_PC；原formal receipt有意FAIL。 | 入口计数不证明55次成功读取，单PC不证明全部耗时根因；不回签uaccess2、不延长1800门限。下一步审计原Source认证成本与调用次数，保持授权/内容认证强度。 |

| G actual九caller Host终态 | 原九项全部9/0/0ignored，1382 filtered，测试677.66秒/总703.24秒，RC0；完整687源、actual source/manifest/digest/completed及launch批准输入前后稳定，generation14来自独立launch argv。见 `source-caller-host-native19-g-sequence14-result.json`、`-receipt.json` 与原log。 | 原Source birth/HS fixture seam范围，不代签Guest、mapped/Prepared、NORMAL四根actual caller。 |

| G严格SYSTEM9真实终态 | 原默认observer独立Guest实际PASS，680.706秒、GDB0/QEMU0、21events，9组canonical请求/reply、PC+4、post_nine_restore/finish齐，inputs_stable；receipt SHA `7da7426ed3c9e18f82d8055755fa2bf27cff33c65f2c686232b448f9b41b8cf4`。真实Root session43251/chunk818507 exit0。 | 仅本G严格SYSTEM9 scope，不代签ordinary action6/取消、NORMAL或完整M1。 |
| H批量摘要只读review（`1adc923b65c1115dfe68f307aa47e6ebc72894202aceef022bc7288c07da54db`） | Root在新 `ordinary-source-cost`（`codex/m1-source-cost`）从G687完全相等后，仅改formal_bootstrap.rs；LE借用原u64表字节整页update、BE保留逐LE，原verify_live次数/alias/权限检查不变，无缓存/额外owner/大scratch/ABI改动。review确认成功预像完全相同；非法L0先多哈希至多4KiB才返回None的有界时序差别明确保留。 | 实际Native栈/递归路径仍须重验，不能由预像相等代签资源或QEMU收益；G源码保持冻结。 |
| H独立旧golden与完整Host | 原G函数独立字节提取给固定3页物理命名golden `d6812553023d2cca226cb66e9c11d91478d8805a9e3246d8ec9e56f63200ee1e`；Root新增valid/最后leaf变化/U拒绝回归且保留全部旧负项。原full formal1378/0/5、default1149/0/4，687源前后稳定SHA `79b53a0c1a7391b0d2e710bb9414eb9a49f978f9cb8ef2bd6e0e2e06884c5896`，session36461/chunk49ecc9 exit0，见 `target/evidence/m1-20261015/source-cost-host/result.json`。 | Host portable feed-only 1MiB合成基准中位1.767，不是live验证器/Guest/Native收益；Source成功路径实际单遍仅24856B/55calls，两遍110calls，不能按11MiB整机Source估算普通读取成本。 |

| G fixture/catalog独立复核（`d09cc4571cb3911748f732a09e1a6688b226e9c857a51b53575c74c7ccc1e15d`） | 接纳冻结fixture/catalog范围无新增功能问题、父核1325文件/687源一致；原配对重生、manifest/provenance/current批准与golden数值政策各按原范围保留。 | 该报告未验收G资源/Native13/Guest，不扩张其结论。 |
| G producer/资源独立复核（`655ccb5e5d96434a2b68bc819e1d0d3b0676bcafe8ecbbe9596abd036e92f521`） | 原20calls outer RC0、Native13原15次脚本/13根，以及四静态child RC0/728前后、原580–2456 slice与原预算获有限复核。Root已另补 `/root/historical_fixture` session31135的真实start/terminal chunk，文件为 `g-original-kernel-hs-static/outer-tool-reference.json`。 | 独立report当前仍PARTIAL，静态outer原工具项未由review取回；Root不从child倒推outer、不编exec UUID、不重复门，也不以补证文件伪称review已接受。 |
| G actual九caller独立复核（`b2b387466531840133522a0ed1fa497ce476516a627a16fb1b1420d4e1972dd7`） | 原exec-c5c15a2c…RC0、9/0/0ignored/1382filtered与687 run前后等Gcompleted；九方法/typed bulk五helper较F逐字一致，typed拒绝断言保留。Root核report SHA与原receipt相符，接纳有限Host结论。 | NORMAL仍仅结构/digest，不是四根materialization；不代签Guest/Prepared。 |
| G strict独立终态复核（`caa88f0cffc64eb8c00bbcd0c0e51169fdd763768c50d790a76d8c5b297f35a6`） | 原exec-694239c9…RC0、680.706秒/21events、九literal角色与digest/unique frame/status0/PC+4/postrestore/finish、完整运行输入与退出raw均父核；gen14/687绑定。Root逐项接纳该strict有限PASS。 | 不代签普通action6/Clock/NORMAL或M1；G ordinary原运行正在独立跟踪。 |
| G mandatory action6 observer独立复核（`f15884136615d059a2bdb4adaa77a8d2df7bdd11f9c75a22ca6b6be7368db5d6`） | 原35个Host方法正文保持，新增必需actual action6成功/同key-AS/页与guard门；父36文件与AST、原36 Host工具RC0获分版有限接受。 | 仅checker/Host范围，当前未签actual ordinary mapped；旧F失败与原1800门保持。 |

| H批量supervisor摘要独立复核（`68b03029b7d19a56f4d6b69172af3e0790ae9d0b4fa4396678853ab6b88877af`） | 冻结687/79b53…c5896，仅formal_bootstrap.rs变化；Root接纳有效预像/LE字节视图/BE原序、完整原alias与leaf拒绝、旧11测试正文逐字保持。明确这是supervisor页表摘要，不是Source内容摘要、无4KiB scratch；非法L0早拒时序不同但无持久结果/owner变化。 | 不由完整Host或feed基准宣称热路径/timeout已修；原F有界PC/80Bcopy仅其有限scope，不能回签旧超时因果。H实际kernel资源门另已完成，不能用服务Native13替代。 |
| H完整producer与原四资源门终态 | sequence15原20calls+自动Native13 RC0，687前后稳定79b53…c5896；原completed SHA `9b21b11c8be6544c6d3fd01fe3222901b2251d27ad7615641b3bb5ff35cb0608`，outer50267/chunk594e59 exit0。四门outer39077/chunk201c7a exit0，双kernel53/完整asm、HS/13negative均RC0。Bootstrap65344/65200、runtime241728、restore0和所有51逐根深度较G完全相等；两kernel BSS30662656/HS2985776均delta0。哈希帧2176/464/272未增加，helper没有单独帧符号，不捏造0。见 `target/evidence/m1-20261015/h-original-kernel-hs-static/actual-stack-summary.json` 与真实outer引用。 | 仅H实际生产/资源范围，保留原65536/507904/131072及递归/循环拒绝门；不继承G Guest或声称性能因果。 |
| H严格SYSTEM9真实终态 | 新H原strict Guest实际PASS，258.637秒/GDB0/QEMU0/21events/inputs_stable，九canonical Ready/PC+4/额外restore/finish齐；receipt SHA `ff7d4d460f1cf5bc3151faea59c9bdbd806b46d17ded79ef0874a04d13f66eb7`，Root58028/chunk2bf1c4 exit0。 | H/G耗时各按独立运行记录，不代签普通mapping或证明旧timeout根因；H actual9Host与ordinary Guest仍在各自scope执行。 |
| 原sealed输出/Prepared交接架构增量 | Root接纳只读owner审计的独立OrdinaryOutput variant/同Resident槽/唯一targetAS有限lifetime，但纠正首次移交点：原IPC Success Reply发布AS Move，才把MM creator/output lease移入AS侧；TakeResult/StartPrepare都晚。现generic AS release没有D130接点、ordinary wire无Prepared/AS result/Transferred，均须新typed composite与hardcut，不能只改attachment类型或以Stale代签成功。原审计2dcd…bc2b保留，纠正收据 `1eca4cfff4964c8d3e86d53847927c4ac31d614012cd540fe9a3c333930a7bd2`；Root已修design的Move与结算合同。 | 当前G/H仅取消路径不受影响；后续必须实证Reply竞争/未领取放弃/MM与assembler死亡/两段Move、原Source Close unknown与单次ACK，不标记实现完成。 |

| G静态outer补证逐项处置 | 独立追加报告 `8a3686cd9f6df433944e50bff7795235d78f31d1eacbb9168565a5404e1aa63a` 已取回原exec-c74fa6d8…真实RC0/22507ms，原536文件复核一致。仅关闭655ccb…旧PARTIAL的outer引用缺口；不重跑、不覆写旧报告。 | 不扩大为Guest或M1通过。 |
| G/H ordinary自然终态 | Root分别取回session17808/chunka1a958与88487/chunk97fb69，outer均124；G1800.238秒、H1800.237秒均FAIL/timeout，各19events、inputs_stable、QEMU0且原PID已不存在。原receipt分别 `c87042f70b00c09e314da450288b41d44d0d9699d2eb825830a4555c5bd906d8`、`77c9c4032e55e90bdf5a21d8e743fdff704b0ab26a6a4eb6fb517dc5faad3f40`；Root收据 `m1-20261015/root-review-disposition/g-h-ordinary-natural-terminal.json`，G独立父核9393b49b…fabefc。 | 没有ordinary成功/失败/finish事件；不能由九Ready或零事件证明未执行业务，也不能证明新发现的bulk门就是实际timeout原因。原1800门不变。 |
| H ordinary终态独立review逐项处置 | Root已亲读独立父核 `9db490824a4797cdb0f2fba02681be1f73ec2444515990d06f9d222a44274d0b`：原exec-ebde091a…RC124/1801436ms，四PID消失后才读停止raw；slot15、78watch/687、22文件/26metadata吻合。接纳H自然失败的有限证据闭环，strict/caller原PASS独立保留。 | reducer因timeout未运行，0ordinary_call不等于没有业务执行；观察P2、完整取消与BULK-PROVIDER-01继续开放。 |
| DOC-CUSTODY-01逐项处置 | Root已同时修正design与本计划旧F2段，第一次移交为Prepared Success Reply发布AS Move，StartPrepare为第二次；独立父核 `d6ef824ec8aca79de732fa4625740207c1cf4ceeebf169ae9218d5d78d56547f` 仅关闭文档冲突，原失败/11文件冻结保留。 | 原产品仍无Prepared AS result/Transferred/typed AS abandonment，不能将文档修正计作实现。 |
| H actual九caller终态及独立复核 | 原九项9/0/0ignored/1383filtered，测试718.37秒/总749.69秒；Root session86397/chunk5eb4dd exit0，687源/366producer文件/5工具/2批准文件前后稳定，generation15来自独立argv，summary `b33675429f7b701d88dca26e352e2e264e3954da7a050a776db07af707c17b34`。独立37265b42…00b1a8接纳strict/caller有限范围；compact JSON派生摘要失配已用原sort+indent2+newline编码更正，旧报告保留，不是源码漂移。 | Source/HS fixture seam仍明确；不代签ordinary、NORMAL或QEMU性能因果。 |
| BULK-PROVIDER-01：I两处原runtime拒绝 | Root在新I分支修正MM-provider旧Package-only白名单及ledger postReady旧Audit-only门；仅实际SYSTEM Assembler8/role11/Entry/key3/三profile与exact MM接口/批准窗口可走新门。Receive、MC publish、result proof、Reply prepare/revalidate都从原immutable request取key；Audit WaitMany仍走旧门。原Package谓词及旧preReady key1/2保持。 | 这是静态可证拒绝条件，尚无G/H现场PC证明抵达；I尚无producer/资源/Guest结果，Native19/MC7私有实现修正不改wire。 |
| I首轮Host与后续review分版 | 首轮687摘要97aa85…54562：formal1383/0/5、default1150/0/4及RV64 check RC0；独立 `b4c2b7e814ab0fdf85f991ce5f50f50e1be70d39074bd1a9c667bb2e21d79d56` 已核原outer、35文件/687与三源diff，仅接受该冻结范围。review2420…d033的preReady key3漏门与Receive revalidate缺口均接受修复：显式拒绝assembler未Ready key3；IPC重验原prepared envelope后再次重验caller/profile再发布Receive。 | 后两delta不继承97aa的Host/RV64通过；最终源须重新完整测试、冻结和Native/Guest验证。BULK-PROVIDER-01保持开放。 |
| I新鲜性跟进review逐项处置 | 独立新收据 `24ad61a691b59f7b4c58588c8a359fbc5739e8361e77c407aa92f79e139fdd04` 核实：原IPC先重验delivery snapshot/附件，再解kernel scratch中的原prepared envelope，用当前ledger/lifecycle/live route调用原validator，之后才Receive发布/terminal effects。WouldBlock/NeedsBulkTerminal无encoded envelope，跳过新gate并保留原terminal重验；未Ready assembler key3明确拒绝。 | 仅静态接点复核，不称完整RISC-V failed Reply效果已测；动态Host复用实际World/原Invocation，仍与Guest分开验收。 |
| I最终源完整Host/RV64与动态gate终态 | 冻结687 SHA `e4ca880ec82de6e3cb5036f55da25d4297a98274dc20ae35cc7f011030ba8017`：full formal1383/0/5、default1150/0/4（Root1769/chunk90e4e4 exit0），RV64 check RC0且同687前后稳定，sort原11项RC0。新actual H sequence15 fixture上的I gate测试1/0/1397filtered、62.98秒，Root12862/chunk7ff9c3 exit0，全部I源/H366产物/工具/批准输入前后稳定；receipt `0a465352f1c9fd05d5187f3f446415df9a80fc8673e6794efa5f1d844b76abe6`。 | 新test先commit Host IPC Receive，再对其原envelope调用共享validator；只证该门及snapshot不变，不签完整RISC-V Receive拒绝零effect/failed Reply。key1/2/4与role为envelope负控，不是各自新InvokeStart。原首RC101/E0425未执行方法、旧97aa、ed38中间稿均保留。 |
| I动态gate review逐项处置 | 独立 `3f96fa5b7ddf8a0806cc9886aeb1902486fb4d5285986e396245a7d6e4d6fc5c` 确认只用两World、真实Ready/key3正例、Package7/key3与实际未Ready拒绝，原九方法正文保持；Root补全首次编译缺失的常量路径后另开v2执行成功。 | 测试scope限制如上，不延伸review为实际Native/Guest；BULK-PROVIDER-01仍开放。 |
| I后两生产delta独立review与effect限定 | Root已亲读 `0c929cf6dfed8cc462a9441a3c1ce0c4c4382561634c335fb9c694f6075d02bf`，其ed38冻结片两生产文件精确等09953，21文件/687与原G IPC/formal_runtime引用有限接受；不继承97aa Host。Root核原formal_runtime:5467/7965/8025/8073：revalidate前可copyout revision0与其余暂存字节，成功commit后才写有效revision3；失败走原abort。 | 因此只声明拒绝时不发布有效Receive/不commit相应IPC权限效果，不声明用户bytes零写；full RV64失败路径动态效果仍未验收。ed38相邻测试修前版本不代签最终e4ca。 |
| I原producer与原四资源门终态 | sequence16原20calls/自动Native13全RC0、301.844秒、687/e4ca前后稳定；Root86467/e6b370→0f7ed7 exit0，completed `ee3ecb2e2659476f15ba6d7a7e3b8e2bc5394fac475c2c830574b325fab82fb9`。Root核三actual ELF原receipt后执行四门，21279/80d528→ffe455 exit0，全部RC0/stable。两kernel各53/fullasm，bootstrap65344/65200、runtime最大241728、restore0；ordinary capability与provider Reply两路径各+736，不能称全部逐根不变。双kernel BSS30662656、HS2985776均delta0；HS123552/trap0/原13负例通过。原17/16递归、cycle拒绝与65536/507904/131072不改。实际summary SHA `cfcdeb45ee1fa834ea5f231bb02d1104b7c44377c178d16bc1d38ea1206dd8a7`。 | 执行前Root修四门runner的旧ed38硬编码snapshot为最终GO路径，原准备与纠正另存，无门重跑/预算改动。新Guest与actual10 Host均须各自终态；资源结果不代签BULK-PROVIDER-01/ordinary取消。 |
| I final Host独立review逐项处置 | Root已核父报告 `43d1fe67bed2e0c9fc9043554c0568cad277786d7f7b876cfa5f213eceab9c34`：e4ca full687重建、原Host与新exact v2原outer各自相符，H365非raw产物/5工具/2批准输入限定接受；首ed38 RC101保留。 | 该review当时未签I原九/完整十caller重跑，后续实际十项另列，不回绑早片。 |
| I actual十caller Host真实终态 | 原九项与新gate同一prefix10/0/0ignored/1388filtered，719.06秒/总724.328秒，26410/0b016a→8118e1 exit0；687/e4ca、366产物、5工具、4authority前后全等。summary `103d0f33d66625dab5fb1cebf824af5e3e85cf5d0c9fc495f66e7936935aec35`、原receipt `fd0421e6732929dc4fa5d042c4a2404cb65805c76d2849bba0bb2b39f77577e4`。 | Source/HS fixture seam及共享validator gate限制保持；summary初次整对象比较path/fresh与二字段pin失配已改显式bytes+SHA，原执行/receipt不改、不重跑。 |
| I strict与ordinary真实终态 | Strict实际PASS247.105秒/GDB0/QEMU0/21events、九canonical Ready/PC4/postrestore/finish齐、inputs稳定，88835/bbb998→4eda58 exit0，receipt `ad0d069302ccdccb7d7d1743a92026430c666d7c033d1438216f00ea5cd48df8`。Ordinary自然FAIL409.111秒、非timeout/GDB1/QEMU0、27events（七ordinary_call及entered stop），28487/05a330→75937a exit1，receipt `560d6b9a4f6d58ccca629f75308aa98569faf1d77a816d51a2d3230ad5064b2a`，输入稳定/原QEMU已退出。真实Header232/首CatalogChunk及Reserved可见，但没有Begin/action6；最后Query/ACK为NoCreator(6)，不是映射或取消成功。 | 只关闭strict有限scope，普通mapped取消仍FAIL；新bulk门后的有限正进展不代签physical/PTE或旧G/H超时原因。I源继续冻结。 |
| J Ready-MM Describe接线缺口逐项处置 | Root及独立review核生产MM首chunk确会调用DescribeLocalWindow；原MM basic只READ_CONTROL、ordinary入口明确拒MM，Source Observe/ReadContent/Close则已有正确MM路由，故只修Describe。Root在新J加exact MmActive/Buffer/op入口及专用dispatch，复用activeMMservice门与原lifecycle Published provider/process/AS/grant/deadline校验，不放宽ordinary rebind。独立收据 `43853a2c43e7204da58657e0a879d13dcf19609f71da80f197c09c9159a2fc69`。 | 两生产hunk静态认可，尚未编译/Guest，不能称已证I现场原因；J另推进HS v9 typed private-init后端，尚无Kernel初始化witness/public Native数据入口，均不标记full loader交付。 |
| J Describe默认范围review逐项处置 | 外部review指出首hunk没有c4 cfg，Root选择实际consumer的最小配置：新MM arm与专用dispatch成对限定c4-memory-import；原ordinary/default路径保持。独立addendum `636aa1cb988cda4a80e3099e385d9c535d5243aedfeca29079ccf436663459d7` 核实配对。 | 两cfg前35ced绿不回绑最终3617；最终全Host/RV64已另跑，原43853静态片保留。 |
| J v9后端与public边界review逐项处置 | 原128个op各增单调绝对页cursor/唯一Init摘要/phase，不增表或页hash journal。Init完整preflight后copy/zero/fence；Applied exact replay不copy，InitAck认证推进cursor，旧页永久拒Init；任意phase仍可原Release/终局ACK。Root增加Kernel exact resident/length/digest关联检查，shared anonymous六动作allowlist和Kernel Prepared明确拒11/12。独立 `7c7546dad7f5a25410dee46382b4470e33125199ea872c509ec9019a1950eaaa` 核八文件有限边界。 | Observe仅回operation Committed，不含初始化nonce/cursor，不能据此清unknown。仍无Kernel creator writer/Building/noPTE证明；Init与InitAck未知须各自保原request及bytes/不可变输出lease。新字段BSS/栈待本代Native实测。 |
| J成对Host与最终冻结 | 最终687 SHA `3617d2c745c0c23ed075bf0007c8ad05f876cf9feb21ad9807f63af9d30985c0`，相对I九源变化；Root full Shared319/406、Kernel1384/1150、RV64 check均RC0且同687前后稳定（Kernel76543/ad7c06、Shared16386/d7db75、RV6429542/8a2c10）。原HS两完整模块v3真实discovery74、原70全保留、全量74/0/0/0filtered，137相关输入稳定；55839/7200e5→f55fdc exit0，receipt `46c18a82f44217e5a01e2890383bba2d3dbdf002e6a169203ab5f2780e3a7b9c`。sort原11终态RC0。 | HS首LedgerStats无Eq/Debug编译失败已改全部11字段tuple；Kernel首新枚举E0004补显式拒绝；Shared首404pass/两旧version8断言改精确9后全通过，失败全部原件保留。HS137 scope不冒称687 before/after；新增protocol测试不铸creator writer。 |
| J新原producer GO | Root按最终Shared/Kernel/RV64/HS全部终态与当前source核符后启动sequence17原producer，session36198/chunk95222f，Native19/MC7保持，WorkspaceMemory私有wire硬切9；新文档在J `workspace-memory-gateway-v9.0.md`。 | 仅GO/运行中，尚无completed或Native资源/Guest结论；首准备脚本误取HS receipt旧rc字段在producer前停止，已按实际discovery/test两个RC字段更正，原outer87f889失败保留，不是producer重跑。 |
| J原producer/资源终态及真实成本 | sequence17原20calls/自动Native13全RC0、330.917秒/6873617稳定，Root36198/95222f→07b88b exit0，completed `4c359f8e78c23a1d76021e95a065cd6bf9465a687a89f8eebfe649e2abbdac20`。Root核3ELF后四原门37466/8ac65c→654506 exit0，全部RC0/stable；双kernel各53深度逐项等I，bootstrap65344/65200、runtime241728、restore0/BSS30662656。HS BSS2985776→2996016，原PRODUCTION_LEDGER同增10240；最大栈123552/131072、trap0不变，但exchange+32、parse+80及17个局部frame变化已保留，不能称零成本。原13负例全通过。summary `3cafd8ea33d73810854cff6063afc31dc38851ce979ac24c55afea07c3b98482`。 | 仅原预算资源验收，不证明实际Init调用、typed creator witness、PTE时序或完整M1；不由最大值相同掩盖实际BSS/局部frame增长。 |
| J strict真实终态 | 独立原strict Guest PASS263.882秒、GDB0/QEMU0/21events、九canonical Ready/PC4/postrestore/finish及inputs_stable；Root87614/72ec6c→156417 exit0，receipt `485933c7a35a495526cfb039ab11db3b55eecccaf86e0d930064bec8efb221cb`。 | 普通Guest93286与actual10 Host39494仍运行，各取自身终态；strict不代签Describe实际使用、action6或普通取消。 |
| J ordinary自然终态逐项处置 | Root原session93286取回chunk2990d9 exit1；receipt `5075ed35a21296824799d2e92aaab468d57438551c8ed07a36ad34ed828fc5f9`：FAIL524.825秒、非timeout、GDB1/QEMU0、inputs_stable、28events含八ordinary_call与entered stop。Header232与CatalogChunk268的Start成功；RecordChunk256的seq37 Start明确返回WouldBlock(10)，随后MM Query/ACK为ConsumedNoCreator(6)。 | 没有Begin/action6或映射取消PASS；不能将WouldBlock称作DeadlineExceeded(8)，不能由公共观察推定具体内核返回分支。Root继续核原Start admission、bulk归还及客户端背压处理；冻结J不改门/不续跑。 |
| J actual十caller Host真实终态 | 原十方法10/0/0ignored/1389filtered，测试799.08秒/总835.185秒，session39494/98472d→29d2a8 exit0；687/3617、366producer文件、5工具、4authority前后稳定，summary `1b6cff848b9b8ab12e52c287acc1ba86850460447fc24c074dd32fde1f72238f`。Root已亲读十方法原名、终态与scope，原九caller及新provider gate同代全部通过。 | 仅Host Source/HS fixture与共享validator gate；不代签新MM Describe实际trap、RISC-V failed Reply效果、PrivateImage writer或完整loader。未重跑或修改方法/断言。 |
| J Start WB静态review及K架构裁决 | 接纳独立 `0c541d3a726918c89d80d049ca290d8f6637f8bb6b4fb9bb06213533ad8b0288`：audit capsule空槽、bulk AS mutation/active-hart、resident D130三类门可达；Audit Drain已有实际consumer，普通InvocationClose不释放terminal capsule。现场分支不可辨；原P03/P07已知未Start退休/原key取消仍合法。Root另在精确J基线K `ordinary-start-backpressure` 实现仅ordinary canonical Start WB的有限恢复，复用原Snapshot Close→Yield→Clock/同ID，不新建owner/队列/预算。 | 不是把J合法失败收尾重分类为协议bug，不宣称已定位现场根因或已修Guest。K仍须真实consumer回归、unknown Move/Close失败/外层到期与原64poll边界，再冻结和Native验证；只改客户端，不扩Kernel准入/容量。 |
| J MM consumer路由局部review处置 | 接受独立review的同源控制流论证：实际seq37为RecordChunk，原consumer只有收到Catalog typed成功才发Record，而Catalog成功必经原Describe/Read窗/append/Reply。因此MM-CONSUMER-ROUTE-01可按该局部效果关闭。 | 未直接hook Describe trap；ordinary整链失败、Record Start WB与后续无action6另列阻断，不能由此关闭BULK父项或M1。 |
| K生产delta与Host/RV64审查 | 独立 `d2fed08a062b4d14145adf58c611625b1ba18b29fedbebe1a344f396c7f211da` 核ordinary-only两个hunk与old history/unknown gate，未发现必须修的问题。Root72项runtime c4全过，default19与完整system-services c4/package-verification449全过；mode11实际原consumer同ID恢复完整七phase+SourceMove/Cancel，mode12连续拒绝沿原64poll退出并留custody。Host39013/e8db2a→172e8b exit0；RV64实际Assembler+client check48408/72cc0f→759835 exit0。 | 首runtime新增Query测试遗漏guard使fixture unwrap None，71pass/1fail原RC101保留；只补test binding后72/0。RV64使用显式J同schema assembler profile，不冒称K producer；Kernel/HS trap仍fixture，不证明现场WB具体原因。 |
| K原producer GO及冻结 | Root核最终687 `b8a9188410a450dcdfd111c8016ef74f088ecb4b3779b9615eb76c6d84f0bd7f` 前后稳定；相对J仅runtime memory产品/其测试/assembler consumer测试三文件变化，原Kernel/Shared/HS源逐字保持。已启动sequence18原20calls/Native13，session50197/chunk5089aa；原签名测试密钥仅用既有路径、不读取内容。 | 运行中，无completed/资源/Guest结论；K冻结不再改源，原J全轮证据保持。未安装依赖/devbox。 |
| K Yield真实接线review逐项处置 | 接受review：role11 Assembler在RV64正确走Ordinary/Yield，无缺少dispatcher；但scheduler的AS switch preflight也可返回canonical WouldBlock，K会沿普通error收尾，有限恢复进展不足。Root在精确K基础另建L `ordinary-yield-backpressure`，仅ordinary exact Yield WB保留原Phase/Pending；不新建owner/字段或放宽Kernel门。 | K原producer18继续自然终态且源不改；未执行的K四资源门仅保留准备，不启动K Guest。L需新的frozen source/Host/producer19与资源/Guest验证；不能继承K原运行证明。连续Yield拒绝由原64poll收口，不冒称逐次Clock截止检查。 |
| K原producer自然终态与独立72复核 | Root50197/5089aa→6793cb exit0，sequence18原20calls/Native13全RC0、286.725秒、687/b8a918前后稳定，completed `e9b37b116a460b463338bde14f89605e2de7b3aa2c9a4043d585dedf3ec5593d`。独立 `os-review-ordinary-start-backpressure-k-20261015/runtime72-parent-recheck/result.json` 72/0/0且687/b8a918与二进制before/after相同，Root已亲读。 | 独立新运行不追溯替代Root旧72的较窄pin；K资源/Guest未执行，不继承到L。完整ordinary运行阻断继续开放。 |
| L Yield修法review、最终Host与GO | 接纳独立 `168f0d5379587ff74bf216682094de38a55c99f161ea18077e788b402825fcff`：原RV64 Yield路由可达、success先回写源PC4再切换/恢复，唯一产品hunk保持原owner/history/outer end；其他家族与unknown不变。最终687 `1c3e183ad86da2c8d66f56410c8a23ed6ae4471f055e77cefac41cb8b93b6194`，完整runtime72/system-services449、RV64实际Assembler均RC0/输入稳定；Host92418/e7e1ab→f63f59、RV6462146/605777→c55ee4。Root已启动sequence19原producer4444/c6a6bb。 | 新mode13完成Start WB→Close→Yield WB→Yield成功→Clock→同ID完整七phase及取消；mode14连续Yield WB在原64poll内退出，无新Clock/Snapshot/Start并保原custody。仍是Host trap fixture；L producer/资源/Guest尚无结论，不称J现场因果已证或M1完成。 |
| K独立父核review逐项处置 | Root已亲读父报告 `1715ef3bee753476725b6bd2825935fee493ff0e058c969e7d1da24bdfe768ae`：原Host/RV64 outer、独立72 before/after、124 metadata/687源、20 receipts/17 artifacts/193 Native输入与139输出闭环；原producer exec-f44539ad…RC0/286755ms另已核。 | 仅接受K有限Host/Native范围，资源/Guest明确未执行；ORDINARY-YIELD-PROGRESS-01留待L自身运行，旧72不回绑新pin，当前复用Cargo路径不作为旧执行binary。 |
| L普通observer自审修正进行中 | Root按Shared真实decode_deadline(words2 ticks,words3 epoch)及J actual请求发现ordinary reducer和Synthetic fixture把两word倒置；另当前reducer只收Start成功、拒同request重试，不能验新合法背压恢复。仅修L两Python observer/test（均不在687编译输入）；要求完整Snapshot/Header/Borrow/Move验证后，精确Start WB不推进业务状态，并只准同semantic body后续成功。 | 默认strict/实际捕获体及原mandatory action6/PhysicalClosed/Source Close/ACK/LA cleanup保持；漂移/假Invocation/非canonical/无成功悬空必须拒。尚未完成验证，不提前开Guest；不是改门绕过产品失败，J/K原失败保留。 |
| L原producer与四资源门真实终态 | Root4444/c6a6bb→06570b exit0：sequence19原20calls/Native13全RC0、278.052秒、687/1c3e前后稳定，completed `858bb6251b32f27fe9d4c1e7ef4df201bd7aa2563a0d7a06e5f2be41e3e6fc28`。Root先核actual3ELF原receipt后四原门82691/fe90d7→6b4cf4 exit0，各RC0/stable，原13负例通过。实际L→J一次比较：两Kernel各53根/bootstrap65344/65200/runtime241728/restore0/BSS30662656逐项保持；HS BSS2996016/ledger2700096/max栈123552/131072保持，唯manifest局部frame2368→2352。 | 不以最大值相同掩盖逐根变化；本次实测仅HS局部-16，其余已核。J后端已有10240 BSS成本仍保留。未启动Guest，observer修正须另取工具/Host/源码watch与实际终态；资源通过不代签M1。 |
| L observer deadline/重验review逐项处置 | 接纳真实合成红反例：首版40虽过，但允许Start重试换epoch或超Header end；现仅Assembler Start及其Snapshot绑Header原epoch/end，attempt ticks可变。Root另核J两次Validate使用不同Reply，故每次检查Reply类型，retained binding排除该瞬态raw；同key/selector Reserved重验及拒绝间MM Reserved Query可交错。MM查询/取消/物理收尾保自身deadline，不能绑Assembler过期end。 | 原错误40/中间失败保留；公开observer只证Header/descriptor/附件元数据，不能称直接比对bulk payload。独立复验已确认原两红trace被拒且MM ACK新service deadline可接受；不代签Guest或J现场因果。 |
| L observer最终冻结与独立Guest GO | 最终verify `72d3f137b75971e01643b06e98d84a447e45e8b00f655d9f28f1c1f33aab199c` / tests `f5382bb649e62671adbb1ad3de62212a397f5b223dc478a1b1943ea26c4e8e52`。Root原脚本完整41/0（76c25d exit0），两Python及全部687/1c3e before/after相同，原36方法AST逐项保持；默认OBSERVER、ORDINARY_OBSERVER和strict validate_events逐字保持。已按原1800秒启动独立strict62958/8520e7和mandatory action6 ordinary84562/2d4ee3。 | 两Guest运行中，各用自身新磁盘/终态；不继承J/K Guest。Host41为合成wire/capture模型，仍须实际observer与产品联合运行；新typed rejection不推进成功phase/offset/Source Move，也不能绕过最终全部取消门。 |
| L observer独立父核逐项处置 | Root已亲读 `e5250d88117ff9a70f2b5137322cbca8e52e1b34d1f46cff155d246ac4c765f7`：15 refs、旧36方法、实际capture/driver与J保持、独立完整41 before/after、原红控制及修后负/正例均核符。仅关闭ORDINARY-OBSERVER-RETRY-01验收器缺口。 | Snapshot运行观察、Record启动恢复、完整取消/父项/M1仍各自开放；无bulk body/私有identity/Guest替代证明。Root不追加重复Host或资源门。 |
| L strict实际终态 | Root62958/8520e7→19c203 exit0，原strict PASS234.842秒、GDB0/QEMU0/21events、九canonical Ready/PC4/post_nine_restore/finish齐，inputs_stable。receipt `86a312507fdfaf4906854853aec2377636dec74b405103ea1af324843ed89954`，Ready实际顺序1,2,3,4,5,6,7,8,11，仍按原set/pair/PM-first合同验。 | 普通84562仍运行，无action6/取消终态结论；时间仅该次运行读数，不作与J/K的性能因果比较。 |
| L ordinary原FAIL与有限进展逐项处置 | Root84562/2d4ee3→139da8 exit1；receipt `4e9a62fb266c1830e972201e7cf0c0e678b358364b028e9d4fb225d73fe0b5de`：FAIL330.184秒/非timeout/GDB0/QEMU0/57events/inputs稳定，verdict_error为capture order。真实seq37 Record Start WB后，同request36的seq45成功；其后SourceChunk及四段PackageChunk全部成功。seq105的SourceMove `[6,0,0]` Start返回`UnsupportedOperation=5`，随后原MM NoCreator/ACK及LA清理，始终无Building/action6。 | 不能因finish markers或已知失败的合法收尾称完整mapped取消PASS；不把5误称WrongState（实际22）。原FAIL及完成序日志完整保留；成功重试只证本次有限恢复，不证明J具体WB分支或所有Yield状态均获peer进展。 |
| ORDINARY-SOURCE-MOVE-01生产接线处置 | 两路独立静态核同一确定早门：phase6不是bulk→formal NoBulk split→ipc_core旧`!BULK && count>1`在解析descriptor/policy/create前返回5。其后原shared caller producer已严格允许phase6 `[immutable Header READ Borrow, Source Move NONE/零deadline/budget/depth]`，原control revalidation/Receive/abort也已支持。Root在新M `ordinary-source-move` 仅撤该重复count-only门，仍由同一原producer在create前执行完整严格校验，不将Source冒作Bulk。 | L冻结不改。旧Host helper非bulk走generic InvokeStart，绕过实际formal seam；Root已将该helper的NoBulk分支接到真实prepare→revalidate→commit，七phase原方法/断言保留。M新增direct split正/负/abort回归与实际新producer/资源/Guest仍待验。 |
| ORDINARY-OBSERVER-ORDER-01架构裁决 | 原observer入口分配全局sequence、restore时emit；L真实Start45可在MM47/49/52返回后才emit，因此全局emit序递增断言不成立。Root接受最小frontier因果预检：全局entry唯一/同frame顺序/原return总序与Snapshot先行须可同时实现，再用entry排序副本执行原业务归约，原日志不改。 | 单纯排序或只检查各role单调都不足，跨role不可实现环仍须拒。仅修M两Python，保原41方法、捕获体/default/PC4/cleanup及全业务门；L SourceMove5的原FAIL不会被回写成PASS。 |
| M WIP测试API接线review | Root核实新direct-output正例误用旧三参数commit形式，已改为四参数原in-place output并assume_init；生产API不变。首轮编译RC101另发现复用Source fixture要求ObjectAuthority<2,480>，新测试误设3；现复用原2槽，第三附件数量负例复用control，不扩大fixture或产品池。 | 两项均为测试接线，原首轮失败保留于m-source-move-focused；修后v2运行中，不能提前签产品/Host/Native通过。 |
| M direct-output首轮回归与独立静态review | Root保留首轮编译失败及v2的2/1失败；后者重复raw handle在parser提前拒，现用同immutable Buffer的独立raw handle测真实三附件policy门，无新Buffer槽。v3 Root43730/308bbd→774588 exit0，3/0，687/eb5f8df2e4ae63618b3f1f591819d16d41b82151af6b1cdcc64017f01c1ef05e前后稳定。独立只读核policy授权2893、exact NoBulk2904–2929均早于create3073，Source NONE Move保原grant、abort先恢复后销毁；actual helper接到同formal split。 | 仅IPC真实事务/有限Source birth fixture；不含RV64 dispatch/调度外壳或Guest。完整Host46983与RV6421428已启动，最终源按687整体freeze，observer两Python另pin。 |
| M最终完整Host/RV64与原producer GO | Root46983/1f76af→3d10a0 exit0：formal1387/0/5ignored、default1150/0/4ignored；21428/8bcc65→d3aa2d exit0：RV64原formal Kernel库检查。两运行687/eb5f8df2…c1ef05e前后稳定。Root已发sequence20原producer70102/6e6080；Native ABI仍19/MC7/WMG9，不将sequence20误称Native20。 | 新全20calls/自动Native13、四原资源门、actual10 caller及独立strict/ordinary Guest均待本代自己的结果；不能继承L，M1仍未完成。 |
| M独立direct-output review回执 | Root亲读focused-parent-v2/result.json（SHA 4673d6c37f3cfb8112ee553b5db6321c86b2cacc6914be550ee96985f99c6b95）：独立原3项3/0/0，编译RC0，687/eb5f8df2…c1ef05e在编译前/后/测试后同值；actual testbinary3c1c809f…7cc3b执行前后稳定。独立precondition v1在Cargo前因源变化停止，未计编译失败，Root自己的早期两轮失败另保留。 | 有限Host事务接纳，不扩大为完整Native/Guest；最终SourceMove/order两个P2需M整机路径及原全部取消门。 |
| M准备文件沿用文字review | Root核实原launch prep虽正确pin eb5/两项delta及新Host/RV64，但validation_references和scope_limits[3]仍沿用L/Kernel-byte-exact-J旧说明。另存native19-source-move-machine-m-launch-metadata-correction.json，明确两源delta、formal1387/default1150/RV64独立实际范围及后续M门待验。 | 原prep SHA94e03aa7…a797425与正在运行的producer输入不改，勘误不替代实际运行，不继承L资源/Guest绿。此为派生文字修正，不是新产品P2。 |
| M原producer、资源门与新Guest GO | Root70102/6e6080→3c65ab exit0：sequence20原20calls/自动Native13全RC0，294.290秒，687/eb5稳定，completed b9fc3c7a874686aaf23cc32bbc3e19a2671b45b55bd94f9ecb4e394353034b47。原四门v1两Kernel因缺输出目录在首份反汇编重定向前退出，HS及13negative RC0；保原FAIL，v2仅补目录并跑两Kernel，98072/81cda4→dfad2d exit0/stable，combined-summary逐项绑定原receipts。 | Root已启动actual10 Host20794/b4740a、独立strict4707/8c2dfd、ordinary44672/b510c2；Guest各原1800秒/新盘/full cleanup门，不继承L。M资源具体逐根/栈/BSS比较待补，当前无Guest或完整M1结论。另存result-label-correction纠正旧runner scope的L文字，不改原result/实际身份。 |
| M资源逐项比较review | Root亲读m-resource-comparison/summary.json：1462项含1374源/六actual ELF及工具before/after相同；M→L两Kernel全部51 depth+bootstrap+restore记录逐项保持（SYS65344/NORMAL65200、runtime241728、restore0），BSS各30662656；HS123552/131072、BSS2996016、PRODUCTION_LEDGER2700096保持。全局frame归一LLVM ID后，两Kernel各仅invocation_grant_digest::<32>由2176→2208（+32），HS无frame变化。 | 不以max相同冒称零局部成本；原两Kernel v1缺目录FAIL保持，不将它归产品或budget拒绝。actual10/ordinary仍运行，strict4707已自然PASS，详细终态另记。 |
| M strict实际终态 | Root4707/8c2dfd→46ffab exit0，246.013秒，GDB0/QEMU0/notTimeout/inputs稳定，原21events、九组canonical Ready/PC4/post_nine_restore/finish齐。receipt 7d6a285e887d234d4586e3c98c14704b931aa8da99a2bd5c52fbdc808d05f031。 | 仅本代strict启动有限门；ordinary44672与actual10 Host20794仍运行，SourceMove/action6/PhysicalClosed/Source Close/ACK/LA cleanup尚无本代联合结论。 |
| M ordinary实际FAIL与mapped取消阻断 | Root44672/b510c2→84f32e exit1：464.384秒、GDB1/QEMU0/notTimeout/inputs稳定、67events/entered stop，receipt6b553fc2ce495294713d8783efda4038335ef1bd546924cd4270ae076996cb6c。两实际SourceMove seq105/115（offset0/1）及Finalize125均Start成功；MM Begin129和action6 seq131同key1/AS4294967305成功，后Cancel133/135/138均OperationDenied7。 | 原FAIL不改，未到PhysicalClosed/Source Close/ACK/LA cleanup，full ordinary/3a/M1不关闭；Source raw不同不推断底层对象同异。Root新隔离副本已定位D130全局reverse RP扫描遇其他Live驱动Device leaf即在候选过滤前返回7；需混合root回归与新Native/Guest证，不能把静态定位当原停机PC诊断。 |
| M observer/producer独立父核逐项处置 | Root已亲读observer父核e28e1128…fea6cf：原48 HostRC0/807ms、旧41 AST/capture/default尾部保持，L原trace仅顺序可过仍拒SourceMove5；仅接纳ORDINARY-OBSERVER-ORDER-01有限验收器修复。producer父核cebf3703…f2fe79的17check全true：实际M20/Native13/193inputs139outputs、687、actual53/两Kernel-v2及原HS-v1四门/原prep保持。 | 不回写L FAIL；M ordinary自己的67event FAIL仍保持。两个SourceMove成功有限恢复旧早门，不证明Source对象别名、PhysicalClosed、PTE-TLB终态或退款。 |
| M映射后Cancel7的原机械owner修复 | Root与只读子审核D130 reverse closure：lifecycle全局遍历每个allocated AS，却用target专用strict Resident遍历器；另一Live block/rng Device leaf在候选RP过滤前产生LeafOwnerMismatch→OperationDenied7。Root在新managed副本ordinary-full-loader仅新增混合root Resident遍历入口并改全局reverse单一callsite，目标root与旧strict方法不改。 | 新Device+Resident混合root/隐藏alias回归待编译；M原67event不改，当前仍不是原Guest停机PC直接采样证明。复用原预算/owner，不忽略整个AS或所有LeafOwnerMismatch，完整loader继续开放。 |
| M actual10 Host自然终态 | Root20794/b4740a→4ac644 exit0：原完整10方法10/0/0、1392filtered，test744.31秒/outer772.178秒，687/eb5、全部producer artifacts路径/内容、工具及四authority输入before/after稳定，source匹配本代completed。NoBulk helper已走同formal split，原七phase方法/断言保持。 | 真实Source birth/HS有限Host seam、validator/auth门；不抵消M ordinary自身Cancel7 FAIL，不代签RV64调度副作用/PhysicalClosed/Prepared/NORMAL或M1。 |
| N混合root回归与原调用红控制 | Root新managed副本N（ordinary-full-loader目录，仍是Native19既有取消前置修复）5154/ea7d55→45ae57 exit0：VM1/creator2通过，687/01e2e2b7…c15885c稳定。Root83063/a3a64c→d89bd7 exit0为预期红控制：只将全局callsite恢复旧strict方法，原新增正例实际RC101/OperationDenied取代WouldBlock，红源前后稳定；finally已精确恢复新修复源。 | 这是对ORDINARY-BUILDING-CANCEL-01机械拒绝的Host反证，尚无新Native/Guest；全Kernel/consumer回归待最终源。旧strict/目标root不放宽，含Device peer的hiddenalias缺attachment仍拒、同root其余Resident仍扫描。 |
| Finalize Closing-vs-Building后续review | Root核实MM在原Finalize实际Begin/Map后设置cancel_requested并执行同key cleanup，故已知Reply可为Closing/Settled/NoCreator；旧assembler只收Building会在Invocation已关闭、pendingNone时沿ErrorInput提前退出。Root接纳这是有限mapped取消consumer的生产接线缺口；新N将接受同key合法收尾状态并仍通过原held Cancel取得终态及清理LA。 | 保留未知Move/transport原custody；不把Finalize任意观察直接当terminal。新consumer三种已知收尾Reply回归待红/绿，完整loader/Prepared债务仍独立开放，不新增可用权限/预算。 |
| ORDINARY-FINALIZE-CLEANUP-01有限红绿 | Root17622/3aca61→bca24e exit1：新增真实consumer mode15在旧Building-only产品上确实Err(Input)，448filtered，687稳定；修后10215/3de8b2→67594f exit0，原方法18模式全过（旧0..14语义保留，新增Closing/Settled/NoCreator均samekey、Finalize InvocationClose→HeaderClose→heldCancel终态→Cancel InvocationClose→LAclose，无sender SourceClose）。Root只改合法state接纳，不以Closing代替terminal，也不改unknown transport/Move分支。 | 最终N源687/8843be430d7fa43765034d44c2fbe9444a3d75d75d2d22442f31c7fdcf57850e仅三产品文件/两测试文件差于M；完整Host52925、RV6443483运行中，新Native/Guest仍待自己的结果。 |
| N完整Host/RV64与新producer GO | Root52925/81ff75→ae7823 exit0：Kernel formal1390/0/5ignored、default1151/0/4ignored、完整services449/0；43483/f7afe7→7e6396 exit0：RV64 Kernel库和actual Assembler typecheck（显式immutable M同schema profile，另pin保持）。全部687/8843前后稳定。独立只读review核三产品hunk/同root后续RP/结构错误/同key与unknown路径无静态阻断。Root已启动N sequence21原producer96378/40253b。 | 本代Native ABI仍19/MC7/WMG9；新20calls/Native13/四资源/Guest待验，不以M actual10/strict或Host红绿代签完整mapped取消、PTE-TLB/退款或M1。 |
| N原producer实际终态与Cargo清理 | Root96378/40253b→c8d071 exit0：sequence21原20calls/自动Native13全RC0、284.044秒、687/8843前后稳定；completed ce1f0fed8ac7b7d575a15ea17583676392c4ac2c9ce9c7d8f0143c7b8f993dd0。Root已核全部原receipt与actual3ELF，发原四门71542/3a4c8e，新runner显式建两输出目录。另按原producer环境逐个核停用Cargo target并删13目录（26,228,074,757 apparent bytes≈24.43GiB），48份留存产物before/after一致；evidence/源/keys/tools/active N及f2不动。 | 清理只是旧编译缓存，未来重跑需重编；逻辑大小不冒称实际物理释放。N资源/Guest尚待自己的结果；不继承M运行，不关闭两个新P2/M1。 |
| N原资源与strict实际终态 | Root71542/3a4c8e→197970 exit0：四原门全RC0/stable。独立actual N→M比较1475 pins（两完整687源/六ELF/工具与本代receipts）前后一致；两Kernel各53条depth/bootstrap/restore逐项相同，65344/65200、241728、0；BSS各30662656。HS123552、BSS2996016/ledger2700096大小保持，布局地址-4096。两Kernel旧strict遍历两实例改为新mixed遍历两实例，frames640/1200各保持，不误称纯LLVM clone差异；HS frame保持。Root strict8323/22bb21→347b95 exit0：218.012秒、21events、9Ready/PC4/restore/finish，GDB0/QEMU0/非timeout/inputs稳定，receipt3669e02697e7bb8d429c5758dc595db71905dc1ca0f60a3e2c1a52df4d95619f。 | ordinary49552/07ee8c仍按原1800秒运行，无新P2或full cancel关闭。源合回仅完成read-only preparation206差异路径/699 selected（195 compiled），主线tasks/progress/reviews/architecture保护，不在Guest终态前应用。 |
| N普通实际收尾与observer终态Query拒绝 | Root49552/07ee8c→8485ad exit1，342.875秒/GDB0/QEMU0/notTimeout/inputs稳定，71events含cleanup restore/finish；原receipt0e819c648ca79ad20d6c6fdd0fa89f58071d7875817a846ec7aec78288ebc5e4为FAIL，verdict Query is not a held live observation。真实Cancel133同key1/AS4294967305返回PhysicalClosed5，SourceClose134/135成功，ACK1375；原Finalize125晚return，随后同key/AS5 Query141、LA Close144成功。 | 原FAIL不改、不提前合回；这足以有限证产品两个P2的真实后续进展，但不证Source私有物理同一性/退款或full loader。新ORDINARY-OBSERVER-TERMINAL-QUERY-01：原Kernel ACK仅标acknowledged，终态key保留可Query直到后继退休；MM原terminal recovery也合法Query。Root仅修observer的ACK后exact5 Query接纳，新正负Host与新独立Guest待验；compiled687/8843不变，不重编Native或改原资源门。 |
| N产品两P2的逐项有限关闭 | 独立review亲核原N 71events/8 actual calls后，有限关闭ORDINARY-BUILDING-CANCEL-01和ORDINARY-FINALIZE-CLEANUP-01：同key/AS真实PhysicalClosed、两MM Source Close、ACK、后继held Query、LA Close0及cleanup。Root接受该范围；Header Close没有独立公有事件，仅以进入后继held cleanup的同源控制流表述。 | M首次停机PC未直接捕获、N原FAIL均保留；不据sender/receiver raw namespace不等重报Source错误，不据公有calls代签私有页身份或退款。独立review维护的tasks及三review合回时逐字保护。 |
| ORDINARY-OBSERVER-TERMINAL-QUERY-01修复与新门 | Root只改原ordinary reducer action3：ACK后仅允许原key/AS的PhysicalClosed Query；未改capture、default或compiled687/8843。新增5项正负，原48方法AST不变，原Python入口53/0；两个Python及687输入前后稳定。见 `target/evidence/m1-20261015/n-observer-acked-query/python-test-result.json`。Root启动独立N2普通Guest（17680/ba4959），同N sequence21原产物、独立盘与output。 | 新actual Guest终态待验；旧N71 derived trace接纳仅诊断，不回写原FAIL。重复ACK/Source Close、错key/AS、终态回退、以Query替代ACK、LA后Query仍须拒，当前修复不关闭完整loader/M1。 |
| N2实际PASS与主线合回 | Root17680/ba4959→dd4f6f exit0，outer336.850秒/原Guest335.619秒；GDB0/QEMU0/notTimeout/输入稳定，71events/50ordinary calls自然cleanup+finish。原receipt `9be04a301c3d69f16a48e02909c4311f01cb6e6e0aa534d457d5829127a18265` PASS；原N FAIL/源/两个Python前后稳定。Root亲核后实际合回206差异，698选中路径与候选相同，原builder inventory全687相同，受保护文档原字节不变。 | 可有限收束上述三个P2；独立review结论由其原tasks/三review维护。strict原N自己的PASS仍独立保留；N2只跑普通observer，不冒称新default执行。仍不签私有物理同一性、退款、完整loader/AS Move/Prepared/Start或M1。 |
| Root完整checked geometry实际consumer | 合入后Root在primary原Finalize改接prepare_checked_layout_with，新增mm_registry_ordinary_layout：完整projection从checker move，同operation在Begin前保留全部image windows/预留bases，15image+Stack为16上限；Begin后复用原plan.place及同一registry核member/Stack双guard，失败或unknown仍同key取消，无image RP/PTE。Root20220/e3456a→4dd1b0 exit0：完整services451/0、actual MM RV64 typecheck RC0、sort-verifier原11项RC0；688/d2fc1d2ec67f04cfd7468f71b1103fba55cfe79e64b641265290ede80264f194前后稳定，见full-checked-layout-host-rv64/result.json。 | 新两member真实fixture验7windows/RELRO和Private relocation值/完整projection/全closure与Stack无重叠/unknown原metadata及Source不重复Begin；16窗口极限与完整ZeroedPrivate实际producer仍未覆盖。新688是后续WIP，N687/8843的Native/Guest只证明此前中间集成，不能套给当前4路径。未执行新全机预算、完整kernel views/backing/Prepared/Move/Start/M1。 |
| Geometry review逐项架构裁决 | review认可gap、partial file page、容量含Stack、原operation unknown、整组placement；提出RELRO初始化与SealedImage输入/输出混淆。Root将内部类型明确改为SealedOutput：所有final readonly含RELRO都必须materialize→CacheWrite→objectSeal，由原OrdinaryOutput认证；不因original W把RELRO改作Anonymous PrivateInit，不增加与该输出路径重复的initialized flag。新测试真实重定位值覆盖readonly与RW两类。 | 当前只消除metadata语义歧义；OrdinaryOutput typed owner/同槽RP桥/HS Close与D130、private Init/InitAck及实际整组发布均尚未实现。源码新sort caller closure已逐文件重审并pin新module，原类型/递归界不变；11项verifier测试不是新Native调用图/预算通过。 |
| ORDINARY-LAYOUT-CAPACITY-01逐项处理 | review定位actual Finalize把Begin前Capacity误分InvalidRequest。Root确认同文件check_inputs已保留CapacityExceeded，已在原Finalize match添加独立Capacity分支并保持!cancel_requested guard；其他错误与Begin后unknown原Cancel路径不改，16上限不变。 | 新actual MM RV64及错误分类复核待验；不为此分类单独重跑Guest，不把之前451/d2fc或N绿套给此后新源码。独立tasks/三review保持其原owner版本。 |
| 新同表输出owner实现边界 | Root在原SealedObjects抽取CacheObject状态，实际Source drive已接共享backend；Source publication/keeper/ref/business custody仍归原Source。原15项Source owner回归通过，随后新Output表variant/facade首轮编译因子模块pub(super)只到sealed而未达objects报5处E0624，现收窄修为pub(in crate::objects)，失败原件保留ordinary-output-owner/output-entry-compile.log。 | 当前Output尚属内部机制WIP，无Native wire、kernel Install/AS attachment或实际MM创建入口。新Output没有Package/Source identity，不能借尚未交付的owner收尾授权发布映射；Source恢复/Output专用负例及全Host/cross/实际预算仍须验收。 |
| ORDINARY-LAYOUT-CAPACITY-01完成有限验证 | 原Finalize在Begin前独立保留CapacityExceeded；actual MM RV64与原sort 11均RC0，最终690/cb190同次Host formal1394/0/5、default1151/0/4和Kernel/MM RV64通过，输入前后稳定，见ordinary-output-owner/final-host-cross/result.json。 | 不推导OOM恢复或真实failed Reply零修改；Begin后unknown同key取消不变。独立review已有限关闭本P2。 |
| Source/Output共享owner原门 | Root完成原CacheObject抽取、原表OrdinaryOutput variant与专用typed ID/owner；Source publication/keeper/ref仍只走原Source。690/cb190实际两Kernel原53门各RC0，bootstrap SYSTEM65344/NORMAL65200，runtime max241760，BSS各30662656，均在原门内；不是新整机/Guest。 | 首次gate因PATH漏已有rg而失败，原件保留；attempt2只补工具PATH，同SYSTEM ELF及新NORMAL ELF。Output尚无Live/Install、MM原namespace/creator lease消费、D130桥或AS Move。 |
| ORDINARY-RESOURCE-COMPARE-ROLE-01逐项修正 | Root与独立review定位comparison v1第二role循环new_gate残留NORMAL，误报SYSTEM下降144；保留全部v1，comparison-v2对同4 ELF/原53records分角色读取，实际两bootstrap对N均不变。仅SYSTEM bootstrap派生比较受影响；runtime六差、restore和直接ELF数据不变。 | 链接符号248行是地址/代码大小/类型，不能声称Rust Source/Slot内存layout实测；Output<=Source仅实际target const payload断言。资源结果只绑定归档690/cb190，不套给后续源。 |
| 合法并存与共享满表正控 | Root审查并合入子代理限cfg(test)补丁；不同namespace Source与Output确实同占两槽，共享满表两种birth均ResourceExhausted，真实Source预留返回并回滚，typed cleanup后才generation complete。4/0，690/3b9cc152674d0e6c2b0530bc0a66577aba4ad388035c0f098f1e6084aed5a497前后稳定，见positive-control-check/result.json。 | 该新全局hash仅测试变动，不覆写cb190资源receipt，也不据此重复整机生产。 |
| 分页最终字节实际消费与有限验证 | Root沿原NativeLoadPlacement加无分配单页物化：原place先核wholeclosure所有bound relocation的base+value，按已排序offset定位页内写集，partial file完整页补零、gap拒绝；MM在Begin前预留单4KiB临时页，实际placement后给每SealedOutput窗口计算原object-domain最终页hash，不分配whole-image。原kernel RP槽上限先限制LOAD+Stack总页数，不能以metadata压缩掩盖巨大零页hash成本。 | 首轮690/e879实际services451/0、Native corpus/load13/0/1ignored、actual MM RV64 RC0；最终改序后690/4c3f11a1ef4bf3b6323bd462da362367f316911b8c7c46328846f78562c606c0的原ordinary17/0、actual MM RV64和原sort11均RC0且输入稳定。见paged-output-renderer/{host-cross,final-check}/result.json；只保留输出hash，不授予kernel output custody/Seal/PTE或Prepared/Start，实际新Native预算和Guest未验。 |
| 分页scratch前Begin半提交review逐项修复 | 独立review与只读代理确认：先存checked_layout再reserve4KiB，容量失败会留下Some且未Begin，下次入口拒绝导致无进展。Root先保留e879首轮绿结果，再将reserve/resize移到metadata提交前；prepare自身失败也不赋值，提交后紧接原Begin。独立复核无第二阻断，最终17项affected与RV64/sort通过。 | 这是源码顺序和原路径复核；未注入真实OOM，不代签MM整体heap可恢复。unknown Begin仍保留未placed metadata与全部None hash，原key/Cancel不变。 |
| 原creator Output custody与共享namespace内部接线 | Root在原lease按16个canonical位置保留Output ID/security scope，cache请求仍只在原sealed owner；同一个namespace pending槽新增typed Output，exact replay在共享gate前，unknown Prepare拦所有旧Source/anonymous/Stack与新Output准入，原Source NoOwner单tag跨Output暂存/恢复。prepare完成全部fallible检查后，原table birth与namespace/lease在同gate提交。 | 创建仍是内部API，尚无Native/MM实际birth callsite；不为制造production callsite提前开放缺少Live/D130桥的wire。最终691/71527df317580eab28d4957210a81aa3b4755e613b25e32fa953d5c3fee4de99的3项新测试与原4项Output回归通过；全Kernel formal1397/0/5、default1151/0/4、Kernel及actual MM RV64、Native loader/corpus13/0/1ignored与sort11均RC0，输入稳定。见retained-output-namespace/host-cross/result.json。 |
| 原取消与终态门接Output | Root把未安装Output的Close/CacheRelease/双方ACK/retire循环接入实际共有Cancel/expiry Query/MM D90驱动，未知保留同ID；完成后才允许AS detach。prepare_cancel/physical close/terminal与ACK/death-key复用的原门均要求lease Outputs排空。 | 只支持未安装cache owner；未来Live必须先Closing、AS detach再Cache Release并接D130，不能直接复用此早ACK顺序。首次编译helper误落resident impl与测试getter机械改名遗漏已修，原失败与旧4项回归结果分别保留。 |
| 分页review后继表达式修正 | 接纳独立review建议，page file overlap地址改为file_offset + (start - segment.address)，显式先算已检相对范围，消除generic high-VA中间加法溢出；原SV39 MM不触达该边界。四文件sort界、decoder与递归语义不变，只重pin此core全文件。 | 不声称generic高VA运行实测；后继源码不能沿用4c3f全局hash。前Begin半提交反例精化为合法后继新request ID的Finalize；同一已失败ID本来按原frame合同StaleRequest，当前assembler helper也总Cancel。 |
| 取消后新工作准入与机械恢复边界 | Root发现仅AS仍为Building不能阻未知取消后的新Output/Stack，已在原lease保留closing意图；Runtime与control取消入口先置位，原recheck在任何新namespace/object变更前拒绝。ExactBegin/Query仍观察同AS，next/Close/retire/Stack abort cleanup保持可恢复。新测试验新canonical与retire后重生均拒，独立只读复核未见第二阻断。 | 一项旧Stack Host断言此前在Cancel后继续creating prepare.unwrap；Root明确改为WrongState，同时仍检原pending完整request与零PTE，原前像单存，非弱化恢复。取消只能继续cleanup。Native创建入口仍未启用。 |
| 691自身原两Kernel资源门 | Root独立fresh编译SYSTEM ELF e472ad1c8d05170059363d17d732ee21e602676b7da7d24ac398f7dd9f312205、NORMAL cd7b40c57bbbb03f3758359097595f8dd9644a53bf923dc898a013d63baf7cd3，原53门各RC0；691源及710验证输入前后稳定，见retained-output-namespace/resource-run/result.json。bootstrap65344/65200，runtime max241792，restore0；BSS各30670848，对N各+8192。 | 原预算/比较器未放宽；新lease ID/scope与closing实际有内存/调用栈成本，不声明零成本。仅Kernel资源门，原N21批准profile/未变HS作为显式reference；无新整机、Native13、MM资源、Guest、Live/PTE/Prepared/Start或M1结论。 |
| 691独立资源对照逐项核验 | 原53记录每role独立读N/cb190/691，691对cb190只generation-exit root +32；begin_retained_creator frame3152（+784）、cancel frame2384（+16），Output cleanup新frame next144/close576/retire192，准备API无emitted frame不可签成本。资源对照JSON 9bd7fec922a11131def8ef02aa5bcf78fd9f39bf3dfae0e84091d211209f3bf1保留。 | Root发现首README把restore-prefix0误写为全文normalized restore相同；原README/脚本不覆盖，README-corrected及readme-correction.json记录PC-relative offset差异（对N SYS3行/NORMAL4行；对cb190各3行）。原restore门RC0不能说全文逐字等同，也不把符号frame称Rust对象布局。 |
| 原代Cargo残留清理 | Root确认无活进程使用后，删除13个旧generation Cargo target，约24.43GiB apparent bytes；48份保留producer artifacts前后hash相同。见 `target/evidence/m1-20261015/inactive-generation-cargo-cleanup`。 | 保留所有失败/成功证据、编译ELF、工具、私钥与当前N/共享Host/cross缓存；不安装devbox，不读取或hash私钥内容，不将apparent bytes称精确物理释放量。 |
| PrivateImage初始写入架构约束 | 原HS WriteCachePage仅CacheResident，原CommittedAnonymousPage须live StartFact，不可冒作Building证明。Root接受原retained creator私有初始化witness与HS原PreserveCommit journal的typed InitializePrivatePage桥方向，严格绑定页/lease/epoch/digest/未发布PTE；审计见 `m1-20261015/private-image-initial-write-audit/audit.json`。 | J已实现WorkspaceMemory v9配对codec/HS/Gateway与后端测试；Kernel Building/noPTE witness、typed writer及其实际consumer仍未实现。unknown须保留原intent，内容确认后才能发布PTE，不开放任意GPA写。 |

当前已交付N的完整输入/Source转交、单页Building映射与实际取消收尾；原N strict及N2
ordinary分别通过，历史F–N失败保留于各自表项。后续primary共享cache/输出owner与完整
geometry只按各自新输入验收。Root下一步是分页最终输出内容、原creator/namespace中的
Output custody与关闭桥、Private Init/InitAck、整组一次PTE发布和两段AS Move；不把内部
owner或metadata称为完整loader。实际NORMAL、Prepared/Start、用户首次执行与M1保持开放。

主代理对下一完整loader的有限owner裁决（只读审计后的实施约束，尚非实现）：
重定位后的readonly image是新输出，必须在原 `SealedObjects` 单一表中使用独立
`OrdinaryOutput` typed binding；不冒用输入Package的keeper/ContentBinding，也不发布
Source handle或开放跨AS借用。原HS CacheResident逐页写入、完整对象hash与Seal合成真实
输出认证后，才可在同一Resident槽内进入 `Live/VerifiedImmutable`，保留原request、page、
lease epoch与输出origin；不重新注册同GPA。PrivateImage/Zeroed/Stack仍走原匿名Private。

该新输出唯一绑定creator/target-AS：Building期间沿原creator custody，首次在成功Prepared Reply发布exact AS Move的同一
composite gate转交AS私有custody，StartPrepare再随AS转交Process；不能把TakeResult、
DraftBound或Query Stale当作首次转交事实。取消/退出须先由原owner关闭未来borrow并给出精确Closing事实，
再detach该AS全部readonly附件。因此不新增通用non-AS retained-shared机制，D130的
zero-remaining→RequiresScrub分类保持；输入Package Source原独立owner始终不进入此门。
但原generic scrub cursor不能冒作Cache Release：须凭同输出原HS Cache Release/ACK
私有收据推进D130剩余数，未知保留request/页与owner，最后ACK前不forget。

新增验证必须覆盖输入/输出认证混淆、wrong-AS/epoch、未知Seal不发布、同槽唯一GPA、
Reply发布/未领取/丢回复、StartPrepare失败或成功的两段线性custody、MM死亡前后分界，以及最后readonly borrower关闭时
Cache Release/ACK未知不提前scrub/退款。原Package Source与所有旧D130多AS用例保留。
G/H源码与正在运行的证据范围不因此改变；新公开wire需另同批hard cut，不先分配opcode。

上述consumer修复后完整kernel Host1367/0/5ignored、sort11项RC0，主代理实际C caller完整9/0，
原件分别 `kernel-full-system-normal-windows-fixed.log`、
`native18-sort-closure-audit/verifier-system-normal-windows-fixed.log`、
`source-caller-host-native18-c-sequence10-windows-fixed.log`。三M1 test helper修正后default/c4各199/0/23；
这些是D前有限Hostscope，不将原23 ignored或旧C Native自动升级。D已按上述门由主代理GO，
原launch参数保存于 `native18-joint-machine-d-launch-preparation.json`，仍以实际终态收据为准。
主代理随后D完整9 caller实际执行9/0（241.98秒）见 `source-caller-host-native18-d-sequence11.log`。
原kernel静态门另发现bootstrap超限：与同16MiB C各自深度完全相同，排除本轮窗口consumer case
导致新增栈。最大frame是 `BootImportWindowAuthority<236>::abort_building` 的42048字节，原栈上
prepared abort同时持有两份PAGES数组，preflight叠加VM branch digest/BLAKE3。修复沿原
materializer.prepared_page_unmaps/window.retirements scratch与既有close互斥证明；不新增owner、
heap或提高预算，不将D完整producer解读为完整kernel门通过。
七 phase Host patch 已接入原 source-caller-host 测试模块，四个拒绝断言保持 exact typed errors
（StalePermit、OperationDenied、InvalidDescriptor）；expected generation 来自独立 producer 请求，
不从待校验 source 推导。独立静态复核无新增问题，见
`target/evidence/os-review-seven-phase-pending-20261014/recheck-v2/result.json`。
当时尚未编译或执行；随后C修复后、D与E实际九caller模块分别执行通过；E原件为
`target/evidence/m1-20261014/source-caller-host-native18-e-sequence12.log`。原分支说明见
`target/evidence/joint-resume/ordinary-seven-phase-auth-negative-audit.json`，Host不代签真实Guest认证。
策略分离后的实际B十三ELF第三窗口叶检查1 passed/221 filtered，July20环境sort verifier11项RC0；
最初sort复验误用默认旧rustup缺rust-src而RC1，保留原log，正确配置后通过。主代理据上述门启动
原producer C，独立sequence10及fresh输出/target；launch参数见
`target/evidence/m1-20261014/native18-joint-machine-c-launch-preparation.json`，该准备文件本身不是运行证据。
旧 tracked C4 profile 仍属旧代；新 CLI producer 不消费其 `machine::manifest()`，C 必须重新生成
epoch8/resident4096 的 pre-ELF/local-kernel/final-manifest。旧公共 manifest 保持原逻辑政策与强
equality，须通过原 nonignored integration 验证；不能继承 B 或 C 的动态生成结论。
矩阵中的198/22属旧容量的冻结 Host；1367/5属下述新16MiB Host复跑，均不代签
source-caller-host、Native或Guest，也没有同次完整 transitive source binding 的声明。
独立16MiB原预算/codec九项有限验证见 `target/evidence/os-review-resident16-implementation-20261014/result.json`。
主代理随后对新16MiB完整 kernel `--lib --features formal-m1` 复跑：原32MiB Host线程栈配置下
1367 passed/0 failed/5 ignored，原件 `target/evidence/m1-20261014/kernel-full-resident16-32m-host.log`；
未包含source-caller-host或实际Native栈。首次漏带Host线程栈配置导致的stack overflow/RC101保留于
`kernel-full-resident16-host.log`，没有变更产品stack预算。新sort verifier11项RC0，
见 `native18-sort-closure-audit/verifier-resident16.log`。
源码摘要门发现的formatter reflow已按与A严格相同的原快照撤回，保留最小数值/严格边界改动；重新pin前核验逆变更摘要。
之后继续原 MM mapping/Prepared/普通 VU entry，再按 umbrella 的 NORMAL/login/shell/VFS/env/
terminal/clean Stop 和 C7 退役门推进。上述有限收据均不关闭 `2.1y.3a`、F1/F2 或 M1。

## Scope and files

- `crates/sos-kernel/src/lifecycle.rs`（F1 的 subject/issuer、LaunchAuthority、pager 与普通 StartPrepare/Commit 消费者）
- `crates/sos-kernel/src/production_runtime.rs`（受权启动与可信调用上下文共同机制）
- `crates/sos-kernel/src/formal_entry.rs`、`crates/sos-kernel/src/formal_runtime.rs`（当前原producer的`formal-m1/sos-kernel-formal-m1`实际入口、dispatcher、动态publication和D90推进）
- `crates/shared/src/kernel_abi.rs`（唯一 Receive 身份 wire 与版本注册）
- `crates/shared/src/audit_record.rs`（origin/sender/charge/provider 身份的共同校验与编解码）
- `crates/system-services/src/bin/package.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/system-services/src/bin/assembler.rs`
- `crates/system-services/src/assembler_runtime.rs`
- `crates/system-services/src/bin/memory-manager.rs`
- `crates/shared/src/memory_service.rs`
- `crates/shared/src/memory_control_anonymous.rs`
- `crates/system-services/src/bin/process-manager.rs`
- `crates/package-native-core/src/native_load.rs`
- `crates/packaging/src/native_load_plan.rs`
- `crates/packaging/src/package_publication.rs`
- `docs/interfaces/storage-formats/package-publication-journal-v1.0.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/assembly_launch.rs`
- `crates/system-services/src/assembly_runtime.rs`
- `docs/interfaces/service-protocols/assembly-launch-v1.0.md`
- `docs/interfaces/storage-formats/assembly-head-v1.0.md`

## Ordered slices

原联合MM实施期间独立发现的完整provenance集合拒绝，先按[tasks6.3](tasks.md)
修复原core并独立验收提交，再恢复已保存的joint7；范围与回执见
[集合审计](evidence/20261012-graph-provenance-set.md)。完整F1/F2和M1继续开放。

完整packaging门另发现的声明carrier服务摘要失配，按原tasks6.4独立修复原
producer/公开夹具并恢复完整Host；不修改生产validator或混入joint7，见
[夹具修复](evidence/20261012-native-notes-service-digest-fixture.md)。原LLVM重建及完整packaging429/0/26通过，
v331有限接纳，6.4按夹具范围完成；普通MM/M1继续开放。

### F1 — 普通launch共同规格与SYSTEM授权

| 项目 | 合同 |
|---|---|
| 前置 | D139、B1；Native version/layout及start-stack审计门 |
| 交付与提交点 | 固定Assembly/Head持久结构、Action lookup、Launch prepare/query/abort、EntryContract slots、MM loading收据。普通SYSTEM authority来自本地assembler初始scoped grant/机器批准service policy；User authority来自admission。二者共用密封StartPrepare/StartCommit，不把包名/配置UserId当授权。 |
| 拒绝/失败/恢复 | 错误subject/grant/scope、deadline==now、布局/EntryContract冲突提前拒绝；不能在StartCommit内分配/查Package或调用provider；不新增第二launch机制。 |
| 必须验收 | T1权限矩阵、prepare/commit/abort与handle escrow、同operation重放；唯一shared codec按实际注册版本，无重复Rust布局。 |
| 交接给 | F2、BP1/BP2、E1/C接口 |

已完成的 bounded common slice 见[tasks 2.2](tasks.md)与[F1 SYSTEM identity evidence](evidence/20261005-f1-system-identity.md)：内核现支持 sealed `ExecutionSubject::System { assembly, package_instance }`，在与 User 共用的 Assembler StartPrepare/Stage/Commit + `ServicePager` 路径中作 exact scope/context/issuer/layout/charge 校验，并由 SealedCaller、Receive、Fault、Audit 和 ordinary exit 共用 canonical identity；BootServiceSet 专用 gate 明确拒绝 System。该 identity 切片交付时 Native ABI revision 为 11（规范 v11.1）；4.1 的普通 ProcessSelf 切片交付时硬切至 12。当前 Source 内容读取候选的 Native major 为 17（[规范 v17.1](../../../docs/interfaces/kernel-abi/native-abi-v17.1.md)），继承 v15.0 的 SYSTEM issuer 与 v14.0/普通 ProcessSelf staging 条款，要求 executable/descriptor exact 17，拒绝旧 major；Receive revision 3、Fault revision 2 和 AuditRecord revision 2（规范 v2.1）保持独立版本；UserRecord/Membership schema 1 仍拒绝 System。此前[B1/F1 独立复审](../poc-to-target-cutover/reviews/20261005-m1-identity-contract-review.md)记录的是当时的基线，不能再读作当前内核/wire 仍为 User-only。

F1 尚未闭合。普通 SYSTEM 的 machine scoped grant 来源与 mint producer、从已批准不可变 Assembly 和 checked deployment 导出的持久 exact ordinary target、BP1/BP2 选择记录与真实 launch consumer 的同目标核对、普通 MM layout/Prepared consumer、raw domain selector 和跨 VM origin 仍须由原切片共同完成。只存在 sealed identity 和 codec 不构成普通服务的生产启动权；B1/BP1 目标 producer 仍按[tasks 2.1](tasks.md)开放，raw domain selector 由 B1/A2 协同、跨 VM 可信 origin 由 B3 消费。F1 的整体验收与 F2 启动交付不能由 2.2 代签。

实际`formal-m1`接点沿原F1/F2闭合：当前current/dispatcher要求BootRoot收据，pager的`active_mm_pager_owner`也要求target处于blueprint roots且subject/issuer为BootRoot/BootServiceSet；ProcessExitDeclare与fatal prepare仍调用BootRoot terminal/D90路径，其中Ordinary selector只是非PM/MM的BootRoot。首个真正普通进程必须以原staged Process/Thread/subject和自身capability table接入current、pager及Exit/Fault，覆盖Prepare失败、Abort、已发布D90的typed reclaim与Completion owner；不得伪造BootRoot收据、角色或固定handle。既有动态publication的reserve/preflight/commit与WaitCore继续复用，已发布ordinary资源的原release机制继续消费。SYSTEM授权从machine-approved service policy经原可信typed mint owner交付LA到assembler初始表；Source/StartupData/Head和checked grant需求都是输入事实，不能自证权限。runtime u64名称由原owner分配，完整RawObjectId不截断为运行身份。这些尚未实现的消费者留在完整2.1/F1/F2范围，不由2.1t的纯合同验收代签。

独立复验及随后完整 formal gate 发现另一入口遗漏，原[tasks 2.3](tasks.md)现按[独立 binary 修复证据](evidence/20261005-f1-kernel-binary-visibility.md)完成：普通 `sos-kernel` binary 的 `proc` 是 library 外的 Rust crate，不能调用 `pub(crate)` 的 `ExecutionSubject::matches_issuer`。保留这个纯 predicate 的 exact 语义和唯一来源，只补必要 public 可见性及其不认证事实/不铸造 authority 的文档，实际 cross build RC=0。原正式脚本复跑已越过该门，随后在 checked profile 比较门 RC=1。此前 host/lib 与 formal-c3 ELF 通过仍只表示原范围；后续 profile、架构债务和整机门各自验收，不混入此可见性修复。

BP1 的当前[144-byte TargetReference](../../../docs/interfaces/storage-formats/native-target-reference-v1.0.md)固定完整不可变Assembly record的原RawObjectId和原112-byte Action，后者绑定完整SOSWSEL2、SYSTEM/User realm和声明名。默认[DAG v3](../../../docs/interfaces/storage-formats/service-blueprint-dag-v3.0.md)与[configuration v2](../../../docs/interfaces/storage-formats/blueprint-selection-v2.0.md)共用同一目标，Selection维持v1/128字节；boot source仍用112字节。原LoadPlan核record/source与独立Store/workspace和完整checked composition，纯codec/resolver不认证committed eligibility/current publications/trust、完整保留、machine grant或User admission。历史DAG v2/112-byte host切片保留[原证据](evidence/20261006-f1-pinned-action-reference.md)。机器批准的SYSTEM source读取与固定由下述2.1.1交付；actual owner的原commit/selection历史认证与launch consumer继续沿tasks 2.1/BP1 2.1a开放项完成。

上述有限2.1t/BP1 2.1c合同已通过Host1492/0/26、本代Native65原20call及原静态门、独立v209验收；原产物保留、metadata归档与owned cache清理见[证据](evidence/20261011-f1-exact-assembly-target.md)。没有普通Guest运行结论。


原 task 2.1.1 的 [boot source 输入闭环](evidence/20261008-f1-boot-source-input.md)已交付：独立机器输入先于 ELF 固定完整 source/Action/EntryContract/ResourceLimits；原 root image/final Manifest、496-byte readonly metadata 和 376-byte StartupData provisioning 同源批准；原 fresh RawStore 在 assembler domain 4 建立 source claim/business Ref，唯一 assembler 恢复链实际读取 exact source。首次/首次磁盘重启 SYSTEM9 与合法磁盘缺 Ref 的 Source-stage 拒绝通过。该 source 选择是无权威输入事实，普通 checked plan consumer、完整 Package 闭包保留、Assembly/exact target、BP2、machine grant/User admission、MM Prepared 和普通 Start 仍属于后续 2.1/F1/F2；既有 PreparationHead 未改作 AssemblyHead。

完整静态 composition checker 已在[独立复用前置](../native-composition-shared-checker/evidence/20261008-native-composition-shared-checker.md)迁入既有 `package-native-core` 的 `no_std + alloc` 边界；host 直接重导同一实现。原 13 个模块的检查函数体、可见性、bounds、borrow 和 canonical bytes 保持，原 host 测试与实际 RV64 编译通过。此项只完成纯检查代码复用，下一步仍需原 Package 服务提供受认证的 immutable content 与独立完整 composition evidence；workspace source 不能自证，也不提供 ordinary launch authority 或 MM Prepared。

见[普通目标边界审阅](evidence/20261006-ordinary-target-boundary-review.md)。本轮静态前置涵盖 deployment subject、namespace matching、resource parent、Action binding 与 load-plan reconstruction，格式代际切换和反例按下节记录。任务 2.1 与 BP1 2.1a 在来源可追溯性及真实 consumer 的同目标行为得到验证前仍保持开放。

#### F1 2.1 静态部署域前置切片

本片沿原 checked factory/import 和 NativeLoadPlan 表达 `Deployment(workspace, realm, key)`：显式 `SYSTEM` 或非零 `UserId`，不新增运行身份或授权来源。SYSTEM 可以位于 SYSTEM 或 normal workspace，实例资源直接受原 WorkspacePolicy 收窄；User 继续受 UserLimits 再受 workspace 收窄。User 资源行只覆盖实际 User，不为 SYSTEM 生成 UserId=0 或伪 admission。

Namespace v1 继续固定完整静态选择，匹配外层 realm 的 User 私有绑定域：SYSTEM 对应 `user=None`，User 对应相同非零 UserId。`None` 本身不授 SYSTEM 权限；checked `/app`、`/deps` 和其余选择不创建 VFS 对象、NamespaceHandle 或 lease。最早 loader 的 Entry 是否需要 namespace grant 仍由真实 EntryContract 决定，本片不新增必需槽，不建立 SYSTEM VFS。本片保留原 DataGrant 的 User 接收者检查：当前 SYSTEM 的 data/mount 不能引用这类 grant，工作区 storage owner 也不能代替执行 subject。空 private/data/mount 是当前首个 fixture 的实际选择，不构成未来所有 SYSTEM 服务的数据访问合同；若需要 SYSTEM view，须沿原 namespace/F1/E 的授权 owner 明确合同，不能伪造 User 或放宽现有检查。`NoEnvironment` 保持独立。

Window/Related/Workspace/Action/LoadPlan 的 producer、importer 和摘要 domain 同步硬切 v2，realm 统一编码为 `SYSTEM=1:u8` 或 `User=2:u8 + UserId:u64le`。namespace 分量仍为 v1 的 OptionUser；旧外层 magic、未知 realm、UserId=0、realm/namespace 错配均拒绝。部署键仍在每个 workspace 唯一，Action 按 `(workspace, realm, name)` 排序，realm 内 UserId 排序，声明/包的宿主序号不成为持久目标。

该切片只验证静态共同表达、重新检查与实际 ELF load-plan 派生。machine scoped grant、User admission、已批准不可变 Assembly 的持久 exact target、SourceFactory、BP1 node/BP2 记录、真实 Start/MM Prepared 与 guest 尚未交付；2.1、BP1 2.1a 和 F2 保持开放。产品、实际 signed ELF 正反语料、完整测试及清理见[静态部署域证据](evidence/20261006-f1-static-deployment-realms.md)。

[生产 assembler 接点审计](../poc-to-target-cutover/reviews/20261005-b1-v3-and-assembler-review.md)进一步固定 F1/F2 的实际前置：旧 assembler 初始六 handle 没有普通 LaunchAuthority/PM client，旧 Entry 在 Ready 前必调 Identity `DescribeRecovery`，Ready 后只有 sleep。D139 的 SYSTEM/normal 共用同一 assembler 主链，由本地批准 profile 与可信本机 exports 参数化；不能重排旧 C4 bytes 或复制常驻 bootstrap assembler。B1/F1 共同交付本地 scoped launch/PM/MM、Package、自域 raw、初始输入及 normal exports 的生产 grant；F2 在 Identity/Credential、用户 namespace/env 尚未运行时完成 assembler 恢复及首普通 loader 的最小交接，原用户 admission 之后仍核真实 Identity。删除 StartAfter 位、忽略 Identity 错误或只报告旧 Ready 均不满足此门。

当前boot路径的有限检查点见[producer23首次/重启记录](evidence/20261009-f1-current23-first-restart.md)：原严格首次PASS；同盘重启在7 Ready后非超时FAIL。公开ReadyFailed摘要只解码固定元组，未证明MM reply/Close或恢复。历史producer19的2.1.2r门交付保持，当前重启及完整2.1.2/F1继续开放；后续query-memory-lifecycle实现由原独立change处理。

当前原graph/Action consumer切片2.1.2g沿完整Package inputs和唯一NativeHeap实施，完整arena及机器backing同源批准；当前Host六组2784/0/30、Native51及两侧kernel/HS原门已通过，新原严格首次SYSTEM9通过（21events/9canonicalSuccessReady/postnine restore-finish，outer RC0/566.569秒），见[有限证据](evidence/20261010-f1-assembler-package-graph.md)。旧Native50严格首次实际FAIL（18events/8SuccessReady，632.882秒，非超时）；独立MM公开诊断将失败收敛到Decommit成功后同一Release的13次Pending，内部ACK原因仍未观察。共用cleanup每次1 Nativepage Decommit、原64 polls/外层64界保持，当前同源实际门已通过，旧失败的内部ACK因果不代签。见[读取设计](package-content-input-design.md)。该临时checked graph不代签source Action、Namespace、参与者覆盖或Assembly/exact target；完整2.1/F1保持开放。

当前完整owner输入切片2.1.2o已沿原machine/Profile/RootImage/Manifest/StartupData批准workspace/isolation/assembler key/全部11项owner limits，唯一Shared无分配codec与原SOSWSEL2复用；selector硬切456、readonly profile680、provisioning prefix560，selected limits独立且受owner收窄。真实RawStore source reader在原ObjectId/Ref/终态范围门后核完整owner，SourceNone只认完整全零。Host四组2698/0/30、Native52/638源、原Native13及两侧kernel/HS、新原strict首次21events/9canonicalSuccessReady/post-nine全部通过，outerRC0/630.781秒。原Host五fixture失败、E验证工具错误及完整归档/清理见[有限证据](evidence/20261010-f1-assembler-owner-input.md)。此项只关闭完整owner交付与比较；独立participant coverage/State/External inputs、Namespace/source Action到原checked deployment/LoadPlan、Assembly/LA/MM Prepared/普通Start与完整F1/M1继续开放。本轮同盘重启未执行。

当前完整composition/Namespace/source Action consumer切片2.1.2n沿原machine/Profile/RootImage/Manifest/StartupData批准完整SOSNSEL2 ObjectId和有限sole-local SYSTEM/同owner PackageInput user=None/完整State与External空集kind；按source canonical revision关联实际包，沿原State/External/Namespace/with_checked_local/NativeLoadPlan核同一Action、Entry与resources。selector硬切496、readonly720、provisioning prefix600；完整owner与selected limits仍分开，原SOSWSEL2 bytes不变。Host四组2703/0/30、Native55原20calls/Native13、两侧kernel51/bootstrap/restore-prefix与HS原13tests/56负门、新原strict首次21events/9canonicalSuccessReady/post-nine均通过，638源同源，outerRC0/615.804秒。Native53 relocation失败、Native54新sort拒绝与其actual stable多函数环分别保留；两path拼接和原BTreeSet逐项insert保持原语义，仅四exact unstable类型按原MAX补有限递归证明，所有预算/NoRelocations/unknown拒绝保持。见[有限证据](evidence/20261010-f1-assembler-composition.md)与[读取设计](package-content-input-design.md)。只关闭静态接点；不可变Assembly/持久exact target与闭包强引用、当前grant、LA、NamespaceHandle、MM Prepared、普通Start/NORMAL/F1/F2/M1继续开放，本轮同盘重启未执行。

原 F1 2.1 的 [2.1p Assembly 持久记录与恢复核心](assembly-persistence-design.md)已交付无权威codec、exact source/完整winner对应和有界恢复：Host1036/0/0、Source641和RV64 no_std库check通过，实际43二进制/1329编译文件完整保留，独立core-v169验收通过，见[有限证据](evidence/20261010-f1-native-assembly-core.md)。复用原SOSWSEL2/RawObjectId/112-byte ActionReference和Package publication winner，不改PreparationHead。完整闭包取得、operation journal/AssemblyHead CAS、真实同目标consumer、BP1/BP2及首ordinary NamespaceHandle分别由同一原owner接通，2.1/F1不因该核心交付而关闭。

原 2.1j 已交付同一 assembler 的 business operation journal codec 和完整历史恢复事实：224-byte Prepare/Committed/Aborted 保持原 token、exact base/candidate 与原终局 sequence，拒绝跨历史 token 复用，当前 Prepare 的 unchanged base 保持 pending，历史终态不由今日 Head 重算。Host1048/0/0、Source644、RV64 no_std库check和独立core-v170通过，43实际二进制/1329编译文件完整保留后清理544060561字节owned target，见[有限证据](evidence/20261010-f1-assembly-operation-core.md)。实际闭包取得、同 owner journal writer/AssemblyHead CAS、取消决定和 Native consumer 继续沿原 2.1 接通；本核心不关闭2.1/F1/M1。

原 2.1w 的[机器批准 Boot SYSTEM issuer 联合交付](evidence/20261011-f1-approved-boot-system-issuer.md)已完成：exact plan 独立批准完整 scope，整代 root/issuer/同时 child 保持原 11 槽容量；同源硬切 ABI15/SYSTEM6/NORMAL5、typed delivery/Close/Duplicate 与原 owner D90，actual formal LA op2 从 current/local grant/Clock 取身份。Host4302/0/34、Native73/原预算门与 SYSTEM9 首次及同盘重启各 21 events/9 canonical SuccessReady/三份 stable current factory 观察通过，独立 v225/v226 接纳有限范围。Guest 未注入 ordinary op2，不实读 Clock counter；immutable Assembly 与本代 runtime 名字的关联、持久 exact target 的实际 launch consumer、普通 MM Prepared/VU/current/pager/Exit/Fault 继续沿原 F1/F2 开放项实施。本片不关闭完整 F1/F2/M1。

原 2.1x 的[本代 runtime target owner](evidence/20261011-f1-runtime-target-owner.md)沿同一 assembler 保留完整 checked correspondence、原 Action association 与 full record/source；pending 在原 persist 前预留，成功后才提交私有非零名字。显式旧 record、A→B→A、provider veto 与新 record 不继承旧 exact child 已通过 Host；唯一 NativeHeap 保留 live pages，history 按实际 retained pages 计算完整 pair，原 source parser 无分配校验复用全部 guards。同652源 Host4313/0/34、Native75/原预算及55完整layouts通过。生产 Entry 在 Ready 后实际执行 Clock、canonical80B Snapshot、LA op2、temporary Close，再绑定 exact child。首次 v4 与 mandatory parent SHA 绑定的同盘 restart-v4 均通过原strict21events/9canonical Ready/三份stable factory及全部10阶段，outer RC0/inputs_stable=true；独立v237接纳有限联合运行期范围，398 metadata成员已归档，2.1x完成。最后观察点是原Clock请求，不能声称回复或读取private owner；普通Namespace、MM Prepared、Start及实际动态lease/复用仍归原F1/F2。

### F2 — 最早普通SYSTEM服务启动

普通 MM creator 接线前，先按[四阶段取消合同](design.md#f1f2-普通-creator-的取消与回收)完成原2.1y：当前Seal后StartPrepare拒绝会正确保留AS handle，但Building abort、BootRoot rollback和Process D90的现有adapter都不能终结这个尚无Process/permit的ServicePager对象。原MM creator负责真实source/backing/resource lease，assembler保持同一LaunchOperation和exact target；成功Move才转交原permit/目标生命周期。未知效果和owner死亡在原custody facts中推进，不能先退款或猜一个新操作。这里是生产creator接入前置，未由2.1x完成。

原2.1y.1已沿原AS arena交付[内部custody与resident lineage](evidence/20261011-f1-ordinary-creator-custody.md)：Active MM与实际assembler child先核才分配，seal固定同一MM pager/target charge，原caller table共用StartPrepare core唯一Move；resident key为封闭来源，完整identity留原AS。Host两配置2411/0/8、同654源Native76原20calls、原Native/kernel/HS预算与63完整compiler blocks通过，独立v241/v242接受有限机制；AS5440不变、storage增加143360，预算未放宽。2.1y.2须在同gate用实际held lease/AS证明旧key afterMove零取消effect，联合fault views/真实backing/scrub/root-ASID和单次账；2.1y.3接实际current MM capability与assembler sealed IPC/source/operation。完整2.1y及普通MM Prepared、Start/VU/Ready/exit仍按原F1/F2门验收。

原2.1y.2a已接[内部物理取消](evidence/20261011-f1-ordinary-creator-physical-cancel.md)：held lease/AS同gate拒绝成功Move后的旧key，Building token/完整coverage先核，共用原D130正反PTE/attachment/actual remaining owner预约与scrub cursor，实际detach后释放预约并消费原views/推进fault floor；原empty root/ASID关闭后move-only lease保留physical fact，新一代旧mutation拒绝。Host default1133/0/4、formal1298/0/4及同654源Native77 producer/66完整compiler blocks通过；它未创建实际Native/IPC入口或ordinary MM operation/source/backing/resource账，physical fact不是refund。2.1y.2的真实borrow lifetime/单次settlement、2.1y.3接线与完整M1保持开放。

下一原2.1y.3a按[实际source与运行时接线](design.md#f1f2-ordinary-source-与运行时接线)联合实施。现有Package窗口读取只产生私有bytes，原CollectedAssembly不持object-page/backing lease；MM boot requester也不提供ordinary target layout。原Package source producer、assembler instance/LaunchOperation、MM registry operation及kernel control/AS/view custody各保留自身真值，创建从实际current MM和原Reply/Invocation取认证；真实Begin/Query/Cancel先核source lifetime和单次结算，再推进materialization/Start/current/pager/Ready/exit。原1.6有限合同已获独立v246 source复审：12项合同门、18处实际anchor及654源map稳定通过，报告 `target/evidence/root-f1-boot-issuer-joint-review-v246/ordinary-source-runtime-contract-review.json`，257376 bytes / `4018353c78147768950a7446f67cb4c0e3d6815ad603dead5e44236443d8d120`；本AS borrow/scrub先于root-ASID，唯一AS handle须由原producer实际交付。1.6合同验收时产品仍为ABI15；当前Source sealed-content READ候选已同源切换Native major17（v17.1），有限接线见[本轮记录](evidence/20261012-f1-source-sealed-content-read.md)。实际2.1y.2/.3/.3a及完整F1/F2/E2/M1未完成。

原 `.3a` 的 MM 死亡接线先按[未发布 source 保留合同](design.md#mm-死亡中的未发布-source)实现：只有实际 Ready MM fatal D90 联合 gate 可消费原 Source owner 的完整 coverage witness，保留原 table snapshot/token 与 unknown custody/charges 后冻结。原 Revoking generation 的实际 Close/ACK 后才经原 frozen reclaim_table 取消、清匹配 pending 并 retire；Source 未终结须阻止 MM control/import 与 generation 复用。ordinary staging 和最终 close 保持严格，unknown Prepare/Seal、coverage 错误、任一联合预检失败、晚 ACK、重放及旧 A/新 B 均需对抗性验证；当前接线未完成。

真实 Source seal→adopt 接入同一 `.3a` 时，先联合原 ObjectAccess/IPC/keeper/D130 与 frozen typed close 排空实际引用，再完成物理 Close/ACK 与 MM control/import/generation 退休；全量 Source-retired 检查不得阻断持最后引用的整个 final-release wave。正常已发布 Source 与 unknown 未发布预约共存的完整收尾须单独在实际交付路径验收，现有私有未发布机制不签该门。

原 `.3a.1` 的 HS v6 CacheResident/Seal/Sealed backend 先沿原 journal/FrameLedger 实现并作有限 Host/同源 Native 原预算验证，见[有限 backend 证据](evidence/20261011-f1-source-cache-backend.md)。它不计 Preserve，只有实际物化后计 resident；全范围预检后撤写，重放保持 sealed permissions/lease，真实释放后才结算。该私有底座仍不产生 Package source/typed transfer 或 MM creator wire，不关闭 `.3a` 的真实 source/Guest 门。

| 项目 | 合同 |
|---|---|
| 前置 | F1、B2的SYSTEM assembler/Package/raw；normal消费另需B3/B4 |
| 交付与提交点 | assembler恢复自身Head后按exact Action读sealed包，MM为普通进程准备layout/stack/TLS/StartupData/grants，PM消费permit。ordinary SYSTEM的初始代码/栈先由MM完整驻留，单Thread服务不依赖未交付的demand heap；仍是普通MM对象而非boot seed。先运行NoEnvironment最小SYSTEM测试服务，再用同机制启动真实loader/Identity/Terminal等；本片不等D真实用户或E完整namespace。 |
| 拒绝/失败/恢复 | Building/SealedUnbound由原creator终结真实source/backing/attachment/scrub/root/ASID；StartPrepare成功Move后只能原permit Abort→StartFailed/目标D90，Commit后原published D90。unknown、lost reply及creator死亡保留同一operation与charges查询/收尾，实际终态后单次结算；loader故障由生命周期观察停止受影响服务。首ordinary ReadBorrowed消费者分别核新sealed输出owner/backing/attachment与原输入Package Source lifetime；不混淆两者认证。 |
| 必须验收 | T2 ET_DYN/栈/W^X/guard/fence.i与Start初始栈；T3真实SYSTEM普通VU entry→typed Ready→exit；T4grant越权/异常退出与无提前退款。 |
| 交接给 | BP3；C2/C3、D2、E2/E3；B4 normal同机制 |

#### F2 后续纵向链的实际接点（2026-10-14 主代理审定）

当前候选 Building 仅是真实空 AS，不能直接称为 Prepared。下一原切片必须在同一 MM operation
中完成 `checked placement → actual backing/PTE → seal → 唯一 AS Move`：

- MC op9 的现有五 action 只交付 Validate/Begin/Query/Cancel/ACK；缺少目标页物化、seal 和 AS
  export 的正式机械入口。只能沿原 current MM、retained creator lease、target charge 和实际
  receiver-local Source 增加受限方法，按原规则登记 descriptor/revision/机器批准并统一 hard cut。
  原 anonymous op7 绑定 boot import/process/reservation 且拒绝 Materialize/Write/Seal，不能换个
  AS identity 借用；不得增加第二 Endpoint、LA authority 或 Prepared registry。
- 在原 graph/input 借用期间以 callback 使用完整 `NativeLoadPlan::place`，整组 bases 只核一次，
  再逐 member materialize。当前 projection 不保留完整 plan，不能被当作 layout 批准。
  首个实际已签名 NoEnvironment SYSTEM fixture 保留段/BSS/relocation/RELRO/W^X 与栈 guard；
  publication-only Sources 零 mapping，不伪造 Env/Namespace/boot-import。
- 首个 mapped-Building-cancel 可限定为一页真实 Private Stack/zero backing与不可映射guard，
  用于验证原resident/PTE/取消收尾机制；它不初始化PrivateImage，也不关闭完整loader或
  SealedImage/ReadBorrowed/D130门。新物化必须重验原creator绑定的当前MM、assembler/LA
  incarnation与deadline；`validate_ordinary_creator_custody`只核AS retained marker，不能单独
  授予新物化。issuer死亡/到期后仍允许原收尾，但不能继续创建；未知gateway/PTE状态保留原token。
- relocated输出不是输入Package rawELF。原`source_factory_creation`/SourceCreation绑定
  authenticated Package/ContentBinding/PackageKeeper，不能直接用于新loader image。只复用
  原对象/resident/cache write-seal机械事务，输出需受限ordinary creator-target typed binding；
  readonly executable保留SealedPackage/content_sealed/ReadBorrowed与真实owner/lease责任，
  不凭`NativeLoadPlan`输出bytes/final flags或MM自报boolean铸造seal，也不必发布公Source输出。
- `Source::ReadContent` 只有 bytes，不授 target backing。目标页必须沿独立ordinary output/anonymous typed binding、原residency
  与 creator 的 target/workspace charge 取得真实 backing，使用原 prepared mapping record/page、
  ResidentPageAuthority 和 VM leaf 事务。`lifecycle::address_space_map` 是 `cfg(test)` Host fixture，
  明确禁止作为生产入口；immutable Source 不能用作 relocation 的可写页。
- 原 kernel owner 核实际 PTE/guard/mapping digest、MM ServicePager、StartupData、Entry所需 typed
  初始槽后 seal；容量预检成功才沿原 IPC Move 交付唯一 AS。当前普通 reply 固定零附件，必须
  正式登记交付 wire；Query 不补铸 handle。随后沿原 StartPrepare 唯一 Move 与 permit/self staging。
- MM→assembler 的唯一 AS export 以原 IPC Success Reply 发布 exact AS Move reservation 为
  首次线性点：同 gate 撤掉 MM creator cancel 权并移入 AS-private owner，原 key 留真实
  Transferred tombstone。发布前的 escrow 可撤回，取消/死亡仍由 MM creator 收束 install
  token、detach/TLB、borrow/private scrub、root/ASID；未知发布只查原 operation/escrow，
  不假定成功或补铸 handle。发布后即使未TakeResult、交付失败或Invocation被放弃，也由
  AS owner的typed abandoned-result closure清理，不复活MM源槽/取消权。
  StartPrepare成功Move是第二次AS owner→permit/目标生命周期转交；失败保留assembler的
  AS与owner，成功后沿permit Abort/StartFailed或published D90。MM据Transferred确认关闭
  原输入Sources并单次业务ACK，不把仍存活目标报PhysicalClosed；unknown gateway/write/
  Close保留原token/request/账，不重复创建或提前退款。这两段均尚未由当前取消切片实现。
- 真实 `dispatch_formal_cap_invoke` 的 StartPrepare 目前沿 `route_start_prepare` 调用不带 caller
  的 external-table `start_prepare`；retained creator 原 gate 要求原 assembler caller lineage。
  `start_prepare_ordinary_creator` 当前仅有 Host 消费者。生产接入须从实际 current Process 取
  原 table/caller，经同一 preflight/commit 转交 creator 与 views/source责任；不能让 generic
  external-table 路径绕过该 lineage，不能以 Host 已成功 StartPrepare 代签真实 dispatcher。

必要门是实际 prepared mapping/resident 事务、Source/charge/generation 错配、部分失败、seal 后
mutation、唯一 Move/lost reply、Move 后旧 key、MM/caller death；Guest先观察实际 mapped Building
取消，再观察同一 NoEnvironment target 的 ordinary VU→typed Ready→exit。formal current/pager/Exit
仍有 BootRoot roster/receipt 接点，必须接原动态 ordinary owner，不能伪造 seed Ready。

### F3 — 真实用户single-member launch

| 项目 | 合同 |
|---|---|
| 前置 | F2、D3、E2/E3、C4；机制接口和admission出口具备后，与D4及G1最小原shell consumer同批实现，D4组织首次登录 |
| 交付与提交点 | 同一launch路径消费真实admission、当前Assembly/Action、namespace、EnvView与stdio，启动普通shell及小应用。/bin仅ActionView；初始User/Workspace从密封context，startup display字段无权威。heap/stack沿ordinary MM commitments。 |
| 拒绝/失败/恢复 | 用户不能请求SYSTEM grants或重放admission；wrong namespace/env/旧Action权限撤销拒绝；执行未知结果查询原LaunchOperation，不重复启动。 |
| 必须验收 | 与D4/G1使用同一真实shell联合验收：T3实际认证用户single-member返回结果/Completion、heap合法fault与guard拒绝；T4用户崩溃仅原owner D90、无BootRoot依赖。三者分别满足各自全部门后才关闭各自切片。 |
| 交接给 | D4/G1联合验收出口、G2、F4/F5 |

### F4 — Promote、Assembly激活及版本投影

| 项目 | 合同 |
|---|---|
| 前置 | F3、E2及原Package publication journal |
| 交付与提交点 | 接用户staging→受权Promote→完整Package/current-trust验证→immutable发布，再单独构造Assembly闭包并CAS本地Head。safe升级先停止受影响writer/撤lease，VFS准备CoW candidate；同schema继承，不兼容schema须exact迁移Action（旧RO/新RW），无迁移则拒绝。candidate durable后与StateBinding一同随AssemblyHead CAS公开，VFS无另一当前safe指针。旧Action/进程pin旧revision；新lookup见新Head。/app与/deps只投影exact实例bytes；依赖失败不退回同名latest。 |
| 拒绝/失败/恢复 | Promote成功/Head失败报告已安装未激活；每阶段reply-loss查询原operation；未授权bytes不能被provider raw权限洗白。满盘保留旧Head，不GC活对象。 |
| 必须验收 | T1提交分离、first-winner与引用闭包；T3从SDK制作/安装/更新，旧Action仍固定旧代码；safe写权须当前合法lease，不能旧Action复活旧writer。至少覆盖同schema分支共享和无迁移拒绝；T6Package、safe候选与AssemblyHead各持久边界恢复无错配。 |
| 交接给 | F5、H2 assembly snapshot、J1 |

### F5 — multi-member与ordinary资源闭环

| 项目 | 合同 |
|---|---|
| 前置 | F3/F4；既有Native ABI/版本/layout裁决已同步 |
| 交付与提交点 | 真实direct ContentBinding装载多member ET_DYN；至少一个非纯RELATIVE依赖调用及两个provider版本改变可观察结果。相同consumer不同binding形成不同closure/instance；补齐MM ordinary Reserve/commit/grow/release和fault consumer，接D122 heap/合法stack fault及process exit回收；权限绑定真实User/Process/Mapping，不能借BootRoot grant。 |
| 拒绝/失败/恢复 | 未知note/ABI/relocation稳定拒绝；无runtime symbol/name search；write窗口关闭后RX/RELRO；unknown资源留原operation/quarantine，不偷退款。 |
| 必须验收 | T2 SDK clean build与relocation corpus；T3真实依赖执行结果、ASLR/heap/stack/all-hart；T4fault/取消/D90资源集合回到合法余量；不得用host ELF解析替代guest执行。 |
| 交接给 | G3真实pipeline、多版本/资源M1验收、J |

F5 的 placement 成本门见[tasks 3.1](tasks.md)：修复前 host `NativeLoadPlan::materialize` 每物化一个 member 都重验全部 bases 并对比每对区间，按原逐 member 用法，一次 N-member 闭包有 `N²(N-1)/2` 次 overlap 比较。[固定输入审计](../poc-to-target-cutover/reviews/20261005-native-closure-geometry-review.md)已用实际 checked 4–64 member fixture 验证调用路径和结果；这是原 F5 的架构债务，不混入 B1 producer。实际 loader 应沿同一次不可变 closure/MM Prepared 布局确定整组核对边界，在首个输出前完成整组 alignment/overflow/overlap 核对，并保留每成员失败不触及该输出的边界；不能仅删掉每次检查，也不新增第二份 placement 权威。当前 host 时间观测不替代实际 member 上限、编译配置、guest budget 和失败/回收验收。

上述修复前 API 已由[host placement 局部交付](evidence/20261005-f5-native-placement.md)硬切替换：`NativeLoadPlan::place` 先核整组，返回私有字段、不可变借用的 `NativeLoadPlacement`；成员物化不能替换 plan/bases，仍沿原 recipe 完成 direct provider/relocation/buffer 检查。每批完整闭包扫描为 `N(N-1)/2` 对，64 成员从 129024 降到 2016；不包含 recipe 的局部比较。完整包装层与实际 fixtures 的 debug/release 正反语料通过，没有 global cache、新运行权威或 quota 调整。此 host view 不代表 MM Prepared、实际 Native 进程或 guest deadline 已交付，原 3.1/F5 保持开放。

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。

## Ordinary ProcessSelf bounded common slice

原 [initial-capability-source-design](../poc-to-target-cutover/initial-capability-source-design.md) 的普通 self producer 缺口先沿 lifecycle/capability owner 关闭。StartPrepare 的 ProcessHandle 只观察，原 Caller Move/Delegate 不能扩权；因此分配明确的 StartPermit target-self operation，而非伪造 source slot 或 BootRoot draft。Native 预留位置义务要求 hard cut 到 ABI 12，实际 fixtures、provenance 和 checked formal profile 需同源重建。实现只新增不可见 self staging 状态，生命周期和 authority 仍归原 owner；同一普通 Commit/Abort/D90 消费其计账。EntryContract slot/policy 来源、原 assembler runtime、immutable Assembly/source admission 及 MM Prepared 仍按 F1/BP1 原项交付，本片只核 common kernel/wire。


### 2026-10-12 原 2.1y.3a 当前接线

Source factory 与 Package v3 producer、同 checker assembler code bindings/projection、
原 LaunchOperation Source custody 和共享 LA deadline 已有同源 Host/Native 有限验证，
见[原 source 接续记录](evidence/20261011-f1-source-package-cache-write.md#2026-10-12source-factorypackage-producer-与-assembler-consumer-候选)。
actual assembler 在取得 Sources 后仍 idle。下一步继续实际 ordinary MM 的完整输入与
Source transfer、current Reply/CallContext/current LA admission、原 creator lease 保留、
Building AS 取消和单次结算；原480B control、8附件、16页bulk机制不放宽，不能以一个
Source或裸plan hash替代完整closure。真实 Guest acquisition、Package death/MM survivor/
physical business ACK与完整 M1各自验收，2.1y.3a/F1/F2/M1保持开放。

2026-10-13 有限完整输入前置：原 `mm_core::ordinary_inputs` 增加 allocating 纯 checker，
从调用方独立批准的 `PackageBootProvisioning`、完整 source selection 和 exact target，
重跑同一 `package-native-core` catalog forest/全部 Action Entry/code closure、
Namespace/State/External、完整 local selection 与 `NativeLoadPlan`。原 assembler
`check_complete_catalog`/`check_selected_source` 仅复用纯检查逻辑；MM 不接收 assembler
projection/Source roster 作为期望。MM 自己重建的 plan member_count 区分 code 与
publication-only roster，后者保持零 mapping。Package framing 沿合同的逐 catalog node
三 u64 LE 长度与原 record/manifest 顺序 objects/provenance；直接填原传输窗口，
重建借用唯一收到的 immutable input，不另造 archive 或 manifest 副本。原 per-package
完整 query 的 closure/provenance 容量边界保持，不把它当 MM heap admission。

`CheckedSource::check_held` 可从同一操作实际 receiver-local Source handle 读取完整
intrinsic Observation，并以 page-local 480B reads 与 checked manifest 中的全部原 bytes
逐字比较；未知/拒绝交原 custody 收尾，不重试未知引用。这是可接实际调用的 adapter，
当前 Host executor 是测试 fixture，生产 MM Receive/ordinary operation 尚未调用它。
原 PackageRecord storage descriptors、exact winner record ID 与 provenance length/hash
均比较；raw index pages 不在 retained input 中，MM 没有重新查询 Raw Ref/storage。
current winner/custody 的交付事实仍由实际 Package acquisition 和实际 Source observation
共同证明。原 checker 含 infallible allocating 路径；显式 reservation/profile capacity
可拒绝不意味着全部 OOM 可恢复，耗尽仍沿原 fatal/D90，不能代签退款或可复用服务。

输入 HEAD `a01c8102cc292c41fb25ccb87862ab192694785e` 加当前未提交候选。
Host `rustc 1.99.0 (b940084d7 2026-09-28)`，cross 固定
`rustc 1.99.0-nightly (9f36de775 2026-07-19)` / `nightly-2026-07-20`。
共同环境为 `RUSTUP_HOME=$PWD/target/m1-tools/rustup`、
`CARGO_HOME=$PWD/target/m1-tools/cargo`、
`CARGO_TARGET_DIR=$PWD/target/m1-ordinary-inputs`。原件保留于
`target/evidence/m1-20261013/ordinary-inputs/`。

| 命令（上述环境） | 有限结果/原件 |
| --- | --- |
| `cargo +stable test -p scriptos-system-services --lib` | 322/0，`host-default-after.log` |
| 同命令 `--no-default-features` | 322/0，新增 per-package cap 后最终一次验收 `host-no-default-final.log` |
| 同命令 `--no-default-features --features package-verification` | 322/0，`host-package-after.log` |
| 同命令 `--features c4-memory-import,package-verification` | 421/0，新增 per-package cap 后最终一次验收 `host-c4-final.log` |
| `cargo +stable check -p scriptos-system-services --lib` 与上列四配置 | 全部 RC0，`host-check-{default,no-default,package,c4}-after.log` |
| `cargo +nightly-2026-07-20 check -p scriptos-system-services --lib --target targets/scriptos-rv64.json -Zbuild-std=core,alloc,compiler_builtins -Zjson-target-spec --features c4-memory-import,package-verification` | RC0，`rv64-c4-final.log`；仅编译纯 checker/adapter，不是实际 Native consumer 验收 |
| `rustfmt --edition 2021 --check crates/system-services/src/mm_ordinary_input.rs`、`git diff --check` | RC0；只声明新增模块格式与当前 diff 门 |

开发中先有 no-default/仅 package-verification 的 E0425：原 coverage helper 引用
c4-only `MM_SOURCE_MAX_BYTES`。将同一个既有格式上限移到原 `memory_service.rs` 的
无条件常量区后，默认 Host matrix 已收口；数值、operation schemas/cfg、Native17/
MemoryControl5/SystemMemory4 均未改。前失败保存于 `host-initial.log` 与
`host-package-before.log`。新增测试最初两个生命周期/索引借用编译错误已修正，
`host-tests.log` 保留；不是通过重试回避语义失败。
额外尝试非 c4 的 Native `--features package-verification` 仍因原
`assembler_assembly.rs:52/74` import feature-gated `runtime_native::heap` 报两处 E0432，
见 `rv64-package-after.log`；该非适用配置缺口没有改成 fallback，也没有计作通过。

新增四个 MM Host tests 覆盖完整重建/唯一输入借用、跨所有 framing 边界、残留/短读/
重排/溢出/per-package 超界、独立 catalog/trust/selection/exact target 漂移，以及实际
Source trap 形状、十项 content metadata、零 seal generation、首/最后字节漂移和失败
输出。原 assembler 的28项完整输入/selection/coverage回归仍通过。
尚未验收真实 MM bootstrap heap 共存容量、实际输入/owned Source 转交、current
Reply/LA/creator gate、ordinary AS/loader/mapping/fees/lifetime、Native完整预算或 Guest；
未来 wire/profile hard cut 仍未启用。`2.1y.3a`、F1/F2/E2 与 M1 保持开放。

### 2026-10-13 原 kernel creator retained-operation 前置

原 `MemoryControlAuthority` 现在保留16个 bounded ordinary operation及其唯一
move-only creator lease。Validate仅预留key；Begin重验当前MM/control、direct
assembler、caller-local child LA/parent与exact typed SYSTEM target，exact重放复用原AS。
取消尚未Begin的key记为consumed NoCreator；ACK只接受该事实或原lease记录的实际
PhysicalClosed。Building/Unbound/AwaitingScrub均拒绝ACK，unknown与lost reply保留原key。
原control retirement在未闭合/未ACK时拒绝，逐项初始化不构造第二大aggregate。
旧直接返回lease的入口仅保留为Host fixture，production创建沿原retained Begin。

identity压缩SYSTEM-only target的重复字段后144B、lease232B，与此前大小相同；
16个operation slots共3968B，另加8B key counter。实际AS/reclaim与bootstrap预算仍须
以新compiler产物验证，不能继承旧 `_start` 仅余192B的结果。
原LA与launch去重域保持：不同LA允许相同launch数字。终态只在原LA generation实际
退休、同assembler后继请求成功准入时按最老ACK prefix回收，不以Meta Close或数字
大小代签退休。live LA及不同caller阻挡prefix时仍可能耗尽固定槽；连续取消与真正
MM caller relinquish/业务收尾的完整consumer预算未验收，不加第二journal或扩大槽规避。

有限验证：19 ordinary primitive/retained tests通过，原MemoryControl回归72通过/2 ignored；
最终Host lib和RV64 lib cross check、定向格式与diff门通过。root全kernel Host检查点
1357通过/5 ignored，随后最后cfg(test)收口由19项affected tests及cross再次覆盖。
原始收据、最终源码SHA、尺寸与范围见
`target/evidence/m1-20261013/ordinary-creator/summary.json`。
真实Reply/Invocation认证、MM owned inputs/Source移交、D90联合cleanup及业务结算未启用，
这不是普通MM Prepared或Guest验收；Native18/MemoryControl6/SystemMemory5/MM Entry v5
须由下一实际joint一起hard cut。原父项保持开放。

Native17隔离测试代际的原20-call/13根预算与首次/同盘重启SYSTEM9观察见
[有限运行证据](evidence/20261013-native17-test-generation-system9.md)。新前置不继承该
冻结输入的预算或Guest结果。

### 2026-10-16 Root：Output 原槽安装和 D130 接点

Root 负责本片架构、产品改动及最终门；subagent 仅在指定末尾测试追加与独立只读核查。
收到的 review 分别落到以下原接点，不以汇总通过替代逐项处理：

| review 约束 | 本片处理与仍开放的边界 |
| --- | --- |
| Seal/target 不能是调用方布尔或裸 claims | 原 Object owner 借用 Sealed proof；原 creator/LA/current MM 重查后借用 target。原 canonical slot 的 PreparedInitialMapping、同 AS/root/layout generation/charge owner 与 retained Active view 共同限定 typed install。 |
| 不得复制 RP/GPA 或伪装 Source | 同一 CacheBacked slot/generation/GPA 转 Live；新增内部 OrdinaryOutput mapping kind，保持 cap-free ID。通用 install/DMA/Bulk/legacy scrub 拒绝该 origin；只有专用 install 复用原 MAC/epoch/attachment gate。 |
| 物理释放必须在 PTE/attachment 关闭后 | 原 owner Closing 只撤新 proof 准入；实际 cancel driver 先原 whole-AS D130 detach，再原 Cache Release。旧 singleton Stack 新准入在已有 Output 时拒绝，避免 pending Stack 路径先等 attached Output 的取消死锁。 |
| 不得新建回收账本或以 scrub 代签 Cache Release | 原 CacheObject 的实际 Released custody 才可借出 proof；专用提交核对原 Detached fact 后，复用原 D130 cursor/count/digest。RP 转为同代 CacheClosed 墓碑，Cache ACK 前不回到 Vacant。 |
| ACK 未知不能丢 owner、页或请求 | 全请求页必须已 CacheClosed 才能发 Cache ACK；ACK 未知保留同一 object/lease/请求/页代际。Virtual Release/ACK、retire 完成后才允许原 AS physical close 与业务 ACK。 |
| ORDINARY-OUTPUT-REQUEST-HASH-01 | cache scan 先比较 operation/object/workspace/page bounds，同一次 scan 的局部 Option 仅在匹配 Output 时计算一次原完整请求摘要；原 Source/cache lane 不新增 hash。reservation 复用既有 sent 摘要。typed install/promotion 也在 scan 前固定一次摘要并先比较页号/ID；不加常驻索引或 journal。 |

实际 8192-byte 两页 fixture 从原 retained namespace、真实 Cache Provision/Write/Seal
取得 backing，沿 factory record、原 mapping/leaf reservations 与 retained views 准备；
后页 typed prepare 拒绝时两 PTE 均无效，原 token abort 后可重试。全页 install/VM
plans 齐备后才提交本 fixture 的第一张 PTE；随后真正 whole-AS detach，Release unknown
不产 proof，错序/重复 accounting 不推进原游标，单页完成不能 ACK，全部完成后
Cache ACK unknown 重放，再走 virtual terminal、retire 与 AS/业务关闭。
DMA/Bulk 的实际授权 witness 尚未在这个 fixture 构造；这里只静态核其显式拒绝门，
不伪造权限补覆盖。fixture 也不等同实际 Native loader consumer 或全 image batch。

本片首次完整 formal Host 留下 1399 passed/1 failed/5 ignored：原 origin 不增长断言
不容纳新增完整 Output provenance。原失败和输入保留于
`target/evidence/m1-20261015/output-live-d130/host-cross/`；非 c4 原尺寸约束保持，
c4 改为明确的 64-byte type ceiling。它不是 Native BSS/stack 预算；本片自身的新
SYSTEM/NORMAL Kernel ELF 仍必须过原资源门，不能继承 691/71527 的 +8KiB 数值。
修订后完整 Host/cross 与实际资源门记录写入同目录的新独立结果，不回填前失败。

本片最终检查点为692文件/`8fff4ae85db228205d1efc0811a0c2e914bc65f6890ad825f63f05e48d786538`，
完整归档在同证据目录 `verified-source-8fff4/`。`host-cross-v4/result.json` 六门全 RC0，
source before/after 相等：formal1400/0/5 ignored、default1151/0/4 ignored，Kernel RV64、
实际 MM RV64、原 Native load/corpus13/0/1旧ignored 与 sort11。未跳过旧 Source、Stack
或 generic D130 回归。v2 原1399/1失败为新增 Stack gate 抢在原 namespace pending gate
之前返回 WrongState；将 gate 移到纯 namespace preflight 之后，保留旧 WouldBlock 和
零消费，不改旧测试断言。v3 六命令 RC0 但文件被并发写成旧691版本，源码 pair 不等，
故 runner 正确 RC1；原件保留。恢复时只以冻结 c624… 原13766B文件精确还原，并重核
全部692 before身份，记录在 `unexpected-source-replacement/recovery.json`；写入者未确认。

`resource-run/result.json` 用同一692输入、711项verification inputs前后均相等；新建
SYSTEM ELF `90526357d83aed2a6f9d7813775e201a6e3534bf96ab0d1090db1b5760956150`、
NORMAL ELF `e12d13266cfc81bcd3572f99207965d4ef06b7c6d46d8e0bb04b68ee679136b6`，
Cargo 均 fresh=false、原53门各RC0。实测 `.bss` 均30,769,152B，比原691增加98,304B；
相对原N增加106,496B。bootstrap仍SYSTEM65,344B/NORMAL65,200B，restore prefix仍0；
相对691仅 generation-exit root从241,792升至243,856B（+2,064B），为当前max runtime。
真实frame中 cancel2672、typedOutputRelease864、typedDetachedPreflight480、
sharedProgressPreflight3088、returnUnattached528B；promotion/install无emitted frame，
不得为尚未启用的真实 creating consumer代签资源。完整逐role差分和输入pin见
`resource-comparison/comparison.json`（SHA256 `f564d3040074c6e00154b05537861aae0db731e6c915ec7c8645b57653827869`）。
restore normalized全文存在offset变化，不能因prefix0或原门通过声称全文相同；符号报告
也不等同Rust对象布局。此处关闭的是本片静态成本义务，不是新整机/Guest验收。

实际 checked-plan consumer 仍须将 canonical placement 的 base 接到上述原 record
factory，完成整个 image（含 PrivateInit/InitAck、Stack）的容量、view 和叶准备后，
才一次不可失败提交；当前只完成 typed kernel 接点与取消 driver。Native19/MC7 尚未
hard cut，实际创建入口、PreparedReply AS Move→Start、new producer/Guest、F2/M1
均保持开放。后续实现必须沿原 owner/namespace/whole-AS 回收合同继续。


### 2026-10-16 Root：原布局跨调用准备与逐项 review 处置

本片由 Root 编写产品状态机、确定 authority/取消/提交边界并执行最终验证；测试
subagent 仅追加真实 fixture，另两项为只读审查。新增 `lifecycle_ordinary_layout.rs`
复用原 AS reservation、RP mutation lane 和 VM retained ledger，跨调用保留 exact
mapping/attachment 与页进度。没有第二 owner 表、回收 journal 或4096份 token 数组。

| 收到的 review / 核查项 | Root 的具体处理 | 验收边界 |
| --- | --- | --- |
| ORDINARY-LAYOUT-OUTPUT-SET-01 | 原 AS 含 Output Prepared/Retained/Live record 后，新增 birth 在纯 namespace preflight 后拒绝；已有对象 exact replay 在前。反例确为 retained prefix 后 late birth 卡取消；commit 后未证同一死锁，拒追加用于保持已固定 layout 合同。 | 实际容量3的原 ObjectAuthority 尝试空 slot2，核原名字、HS、lease/table 均无变化；原 prefix 仍走完整取消。不误伤旧 Stack-only。 |
| 创建顺序与 canonical slot 不同 | 原 namespace MappingId 按 birth 顺序；最多16个局部 views 按原 MappingId 插排，AS records 仍用 canonical slot。 | 真实两对象逆序 `[1,0]` birth、canonical placements、原 view epoch；D130 以实际 cursor 选择 owner/page，不假设 RP 顺序。 |
| 完整页准备前不能发布 PTE | 原 AS/RP/VM 各自保留准备；整组提交核完整零 PTE root、全部 exact pending attachments、records/views/counts，后续仅断言式提交。 | 两个8192B对象，前三页每个 prefix 都零 PTE、batch commit WouldBlock；第四页齐才发布4张 RO/NX PTE。内部 Output-only，尚无 prospective full-image seal。 |
| 跨调用准备也必须可取消 | 实际 detach-with-outputs 接入全 prefix 预检/反向撤准备，再进入原 D130/Release/ACK/retire。 | LA 过期后3页 prefix 自动 unwind、零叶/零 D130页，原 owner 与 HS unknown/ACK 重放继续闭合；完整4页则走真实 D1304。 |
| 资源与复杂度不可由字段推算 | VM 新查询仅用局部 topology scratch；RP exact pending 放原 mutation lane，不建索引。 | 容量固定，RP 按每叶扫描原 slots 的静态上界仍约4096²，不能称线性或实测耗时。实际 ELF/BSS/完整路径栈另跑原门。 |

首次完整 formal Host 保留为 `target/evidence/m1-20261016/ordinary-retained-layout/host-cross/`：
693文件/`eae2c7f94d9e0bf87abe5bb5d5a6189f1fe35025b6405eefdc30271d37ba4868`，
before/after稳定，1403 passed/1 failed/5 ignored。失败为新增 VM test 在已有有效 PTE
时误预期 Corrupt，原 topology gate 正确先返回 LeafAttached。失败输入693项完整归档
在同目录 `failed-source/`；只修新增断言，不改产品或旧测试合同。后继结果另存 v2。

原 fixture 文件的旧195186字节完整 prefix 与692检查点逐字相同；实际双对象测试
追加在末尾。上述内部机制不等同实际 checked-plan consumer 或 whole-image loader：
PrivateInit/InitAck、ZeroedPrivate/Stack 合并准备、首 PTE 前 prospective seal、成功提交
后的 wire Query/replay、AS Move/Start、Native hard cut、新 producer/Guest 与 M1均开放。


后继完整检查点为693文件/`3bd4769a1636d32b00f5b5b0f439f4375bd43942f33a990b71539dcedad923af`；
`host-cross-v2/result.json` 六门全 RC0、source pair稳定：formal1404/0/5旧ignored，
default1151/0/4旧ignored，Kernel/MM RV64各RC0，原Native load/corpus13/0/1旧ignored，
sort11。完整源码保存在 `verified-source-3bd476/`，首轮失败保留不覆盖。

同一693输入的 `resource-run/result.json` 两个新ELF与原53资源门各RC0，源码及712项
verification inputs前后均相等。SYSTEM ELF `119d20c95eaea244d18f2c410494ab82d27ae9427de79ff6019a9f8704c736c0`，
NORMAL ELF `745b6dd4f50fc976d8645891631bcfc3ffa5ca82b2609e51536e8c1e3b776ab2`，Cargo均fresh=false。
BSS均30,769,152B，相对上片692增量0；bootstrap仍SYSTEM65,344/NORMAL65,200B，restore
prefix仍0，但normalized全文有offset差异，不能声称全文相同。唯一变化的原资源门是
完整generation-exit路径由243,856升至244,432B（+576），仍为max runtime；该root自身
frame仍32B，不能把完整路径增量写成root frame增量。实际detach-with-outputs frame
3584B、retained-layout preflight自身2512B、其VM walk实例3232B；abort可能内联，无独立
emitted frame。整组prepare/page/commit均无emitted frame，未接实际consumer的资源门
保持开放。完整逐role差分、原profile/HS reference和证据pin见
`resource-comparison/comparison.json`（SHA256 `2a305e42d6edaaa988b8ee72f7e4edc4e0106905e68ff3eb3faa1a158648b6d1`）。
本片OpenSpec strict与git diff门通过；四份独立review文档由原review任务维护，Root未代改。


### 2026-10-16 Root：PrivateImage 原 Preserve 与单页 intent 接点

上一goal轮已形成693/3bd476完整实现与验证，属于progress。本轮继续实际整幅创建的
PrivateImage前置，不改写原M1完成标准。Root定义并实现状态机与最终门；subagent只作
限定的typed槽机械迁移、真实测试追加和只读审查。四份独立review文档继续由原任务维护。

原creator的Output数组改成同一组canonical `initial_backings`（Output ID binding或
Private window），不另加private owner表。Private保存真正的Virtual/Preserve原请求、
原record、原owner、transaction phase与确认页前缀；没有通过Cache/Source改method
代签。原initial_backings必须全部关闭才能AS物理/业务关闭或退休MC。旧singleton Stack
仍保持原合同，暂不与新Private共存；实际whole-image Stack迁移仍开放。

MemoryControl原owner新增且只新增一个4096B body及一个当前页intent。`init_into`在最终
authority存储原地初始化，未把body塞进16个creator或128个anonymous slots。当前MM
staging入口只允许Ordinary/private/RW/NX的current UAccess范围，每段至多480B；先完整
快照和固定zero tail/完整Init digest，任何HS效果之前才发布intent。精确重试不重读VU
内容；同页改地址/长度StalePermit，别的owner争用WouldBlock。Init unknown保留原body
和nonce，Init成功才转逐页ACK；ACK unknown仍保持RP Reserved，认证ACK才令原同槽
RP成为OwnedInitialized、推进原window cursor并清body。Materialize本身没有初始化证明。

取消不要求新LA/MM准入：单调Closing后先核整个未发布RP前缀没有VM引用，再关原RP
mutation lane。原Preserve与Virtual逐个沿原Prepare查重/终止/terminal ACK收尾；只有
两个terminal都认证后才退役RP generation、清当前intent和原canonical slot。尚未发送
Preserve的早期Virtual phase直接关闭Virtual，不伪造Preserve缺席证明。实际runtime
cancel driver已调用这条私有关闭链，再回原Output/Stack/whole-AS D130。

收到的review逐项处理：

| 项目 | Root处置与证明边界 |
| --- | --- |
| 后页真实VM容量失败 | 真实两Output夹具的第四页跨L0，前三页后以正式alloc_root耗尽table pool、保有leaf容量；实际prepare返回ResourceExhausted，三页RP/VM准备与零PTE保持，池满时取消/退款。新定向3case已通过；尚非actual runtime/MM死亡交错。 |
| typed槽迁移空槽断言 | `ordinary_output(2).is_none()`不能证明Private也未占槽；按review改回原统一表 `initial_backings[2].is_none()`，保留原断言语义。 |
| Private重叠窗口 | 在namespace commit之前，原mapping validator遍历已有Private records；拒绝不同slot但重叠base/pages，零名字和HS效果。不以限制单slot代替多窗口支持。 |
| 混合单类取消死锁 | Private未组合布局时，Output-only target/layout均拒hasPrivate；反向Private birth拒已有Output record和旧Stack。未发布Output/Private可共用原槽集，但不能借旧单类入口发布PTE。组合whole-image接点必须一并取代此边界。 |
| HS ledger与快照不能复制 | HS已有cursor/nonce/Init phase不改；Kernel只保当前body与原window确认前缀。HS Observe不包含初始化状态，不能消未知。ACK只推进页初始化，不能冒充Preserve终局ACK。 |

本轮不产生Private PTE、InitialLayoutSeal或AS Move，也没有actual creating wire；
Host专属Applied-Lost backend与既有真实HiveBase初始化回归分开验证，不声称Host夹具
执行了HS生产data plane。真实current-MM UAccess消费、combined Output/Private/Zeroed/
Stack、全plan总容量、首PTE前prospective seal、PreparedReply/Start Move、新Native/
MC硬切与producer/Guest仍必须继续交付。新typed槽实际字节与完整路径栈必须用本片ELF
单独测量，不能继承693的BSS或+576路径值。


本片最终696文件/`f0c2a26511a842dfe170da107b224f9fd47879f46dd45ec018873b0024b10380`，
源码完整归档 `target/evidence/m1-20261016/ordinary-private-init/verified-source-f0c2/`。
原首次完整attempt (`host-cross/`) 为696/a45fdf…：formal1408/0/5旧ignored与default
1151/0/4旧ignored通过，RV64因新cfg(riscv64)代码错误引用lifecycle私有常量导入报两处
E0603。原696输入完整保存在 `host-cross/failed-source-a45/`；只将两处导入改为shared ABI
公开常量，未改变480B上限或权限。后继 `host-cross-v2/` 同源before/after稳定，原六门
各RC0：formal1408、default1151、Kernel/MM RV64、Native load/corpus13/0/1旧ignored、
sort11。新增真实VM耗尽、两个Private Applied-Lost/过期cleanup和staging security方法
均在完整formal roster实跑。

额外直接 `cargo -p hivebase --lib` 的Host尝试因原sbi-rt RISC-V汇编寄存器不支持x86而
RC101，因此七命令outer v2仍为RC1，原回执不覆盖、不改绿。改用已有原two-module
carrier配方，只重定向绝对源码路径到当前工作树，保原Cargo lock，复用已有m1-f2-host
缓存，无产品stub或新增依赖；`hs-two-module/result.json` 的74个原FrameLedger/
WorkspaceMemory测试全过，含4项真实PrivateInit原data-plane/ledger回归，carrier/源码
pair均稳定。它不代签whole HiveBase Host、SBI或硬件。六门与此独立HS范围的接受记录
在 `accepted-host-and-hs-validation.json`，原失败与两行修复差异在 `preserved-failures.json`。

本片自身 `resource-run/result.json` 同696输入/715 verification inputs前后稳定，新
SYSTEM ELF `f06fc0f05e69546354832ab96a083fb3d62bd4ceec6a91d59d56640c174cfebb`、NORMAL
ELF `cb758ff69054c9fa285b003cb442dd6368a2356fa8aff1ff20b205136d583ead`，Cargo均fresh=false，
原53门各RC0。BSS均30,896,128B，相比693增加126,976B（124KiB），相对N增加233,472B；
不能把单body4096B误写成全部常驻成本。最大完整runtime路径244,784B，比693增加352B；
exit自身frame仍32B。SYSTEM bootstrap65,392B（+48，距原65,536门144B），NORMAL65,232B
（+32），restore prefix仍0但normalized全文不相同。实际creator Begin frame18,512B，
由原3,152增加15,360B；cancel driver2944、Private beginClose384、cleanup step160、
cleanup commit208、finishClose1168B。Private prepare/materialize/snapshot/InitAck/bind
没有emitted frame，未接actual Native consumer，不能以本资源结果代签其运行栈。逐role
全部53记录差分与输入pin见 `resource-comparison/comparison.json`，SHA256
`7467b7ac238f9fd798c1cc944c5c3a877a93efb1d616b547b48225fbdb79cda1`。原批准profile/HS参考
没有修改；尚无本片新整机、Native13或Guest验收。未来组合layout仍须节制重复record/
constructor成本并守原bootstrap/runtime门，不能扩池或降低门来掩盖超限。

### 2026-10-16 Root：逐条 review 归并与已安装 Private 的回收边界

Root 继续控制产品状态机、接线顺序、最终门和完成判定；测试 agent 只追加真实
夹具，资源 agent 只实现 Root 确认的 typed RP 接点，只读 agent 检查整条取消链。
四份独立 review 文档仍由原 review 任务维护。

| 收到的 review | Root 处理 | 当前验收边界 |
| --- | --- | --- |
| Private final / OVERLAP-01 | 接纳 696/f0c2 的有限关闭与原失败原件；不把 Private-vs-Private 几何检查扩成全混合布局。 | 原六门与独立 HS 两模块 74 项分记，whole-HiveBase Host 架构编译失败保留。 |
| 首 PTE 前 seal | 从原 installed seal 抽共享纯 record/window/guard/pager/StartupData/Env 检查；新增只读 candidate 门另核原 creator/charge 和完整记录集逐项合法性。旧 live seal 保持原 reservation 与真实 PTE 核查。 | candidate 不 mint 提交能力；全组 retained RP/VM/views 联合调用尚待接线。 |
| seal 与 Start 阶段边界纠正 | seal 不新增 Entry/SP/TLS 输入。原 InitialThreadPlan 的执行语义抽成同一纯 helper，仍由原 Start 路径调用。 | 不借 seal 提前发放执行权限，不另造启动格式。 |
| Private Released 与终态 ACK 之间的 RP 身份 | 只有原 Preserve 认证 Released 可借出 proof；真实 Detached 页通过原唯一 D130 planner/cursor/count/digest 核平，转成同 generation 的原 AnonymousReserved closing 身份。 | 所有实际 materialize/initialized prefix 关闭前拒 ACK，未物化尾页不产生虚假 RP。真实 ACK 后原 finish 才退款。 |
| 已安装 Private 取消次序 | runtime 先撤 retained prefix / 整 AS D130 detach，再依实际 RP identity 找原 canonical owner，驱动 Private Preserve Release；Output/旧 Stack 保持原各自回收分支。 | 禁止合成 scrub receipt，禁止按 canonical slot 猜 RP 游标。unknown 保原请求、phase、intent。 |
| seal 后 creator 取消边 | 原 sealed-unbound 仍属 creator，接回相同 whole-AS D130。原 view owner 从该 sealed layout 读取同 layout generation。 | DraftBound 所有权已转给 process 后不得再走 creator；不增加 seal rollback 路径。 |
| 资源余量 | 继续以 SYSTEM bootstrap 65,392/65,536B、NORMAL 65,232B 和 Begin frame 18,512B 作为上片实测事实。 | 本片必须重新测自身 ELF；不提高预算，不继承上片成本。 |

本片尚未完成 Output/PrivateImage/ZeroedPrivate/Stack 的统一原子安装、实际创建
wire/consumer、PreparedReply AS Move、Start/Ready、新 producer/Guest。M1 保持开放。

本片最终输入仍696文件，SHA256
`d04df2569e88b550169e810047144370b4d8f27bb03d5afa08bd6e053ed9a826`；相对
f0c2改7项、689项复用。完整源码保存于
`target/evidence/m1-20261016/ordinary-private-d130/verified-source-d04df256/`。
Root亲核 `host-cross/result.json` 原六门RC0、before/after稳定：formal1411/0/5旧ignored，
default1152/0/4旧ignored、Kernel/MM RV64各RC0、Native load/corpus13/0/1旧ignored、sort11。

新增两页Private fixture先经真正factory/Materialize/Init/InitAck成为OwnedInitialized，
再用原mapping/view、claims/MAC/epoch install与真实RW/NX PTE进入原D130。Release
applied-lost时不能取得Released借据，原页和游标不提前动；原Release重放后逐原cursor
核平，最后页前ACK精确WouldBlock；terminal ACK applied-lost保原closing identities，
原Preserve与Virtual双ACK之后才finish、退款、PhysicalClosed及业务ACK。wrong-window/
operation、wrong key、乱序与重复页均拒绝。夹具没有Output或whole-image mixed consumer，
没有声称执行production HS数据面或完整runtime driver。

另逐项处理独立review `ORDINARY-PRIVATE-D130-STACK-ROUTE-01`：Anonymous来源同时
用于原singleton Stack，不能当作Private证明。Root已使实际production共享selector
同时匹配原lease的Private identity，未匹配时保留旧Stack分支。原真实Mapped Stack
经过D130后以同一原页验证selector为None，并继续原Release收尾；新Private同一selector
为Some(0)。这关闭本片自身的路由回归，不把它扩成整个runtime/MM-death/Guest验收。

candidate新测试在无PTE、无reservation AS上验证完整合法投影可只读校验，坏StartupData/
Env、重叠、Stack guard、窗口、generation、重复id、offset和digest均在零效果下拒绝。
首个定向测试误把原ReadBorrowed写权限先拒的OperationDenied预期为InvalidDescriptor，
原失败日志及对应lifecycle单文件保存；只修新断言，产品拒绝合同不变。两次探索性非test
Host cargo check的cfg/尚未齐备类型错误原日志同样保留，不当作最终formal/RV64检查。

同一696/d04输入的SYSTEM与NORMAL新ELF各原53门RC0；715项verification inputs
和source pair均稳定。SYSTEM ELF
`fcc1e4de41da8a9ea4ab97a3ce9126b7c6cc6f5454555e28e2014e7a858558a3`，
NORMAL ELF `132cdc17442466ee7834443bc40d45775f76ed6d775c341e9833876597a8265e`。
BSS均30,896,128B，相对f0c2增量0；max完整runtime244,928B（+144），原预算507,904B。
bootstrap SYSTEM65,360/NORMAL65,200B（各-32），原65,536B预算余176/336B。
Begin自身frame仍18,512B，取消driver3,120B，Private typed lifecycle closure960B、
RP preflight1,776B；candidate无emitted frame，不代签未来mixed调用者。restore prefix仍0，
normalized全文有差异，不声称逐字相同。详见本片resource-comparison/comparison.json。

下一步仍须把上述共享seal gate实际接入组合retained records/views/RP/VM全组预检，
统一PrivateImage/ZeroedPrivate/Stack，完成实际创建wire、AS Move/Start与新Guest门。
sealed-unbound取消边本片已接回原D130，但未单独运行新的完整外层driver正控，须随
实际mixed seal/Move失败交错验证；不由内部Private Building夹具代签。

### 2026-10-16 Root：四类 backing 统一原布局与首 PTE 前联合 seal

本片Root直接实现统一layout、类型准入、seal线性化点与取消接线；资源agent限定在
Private kinds和原RP retained gate，测试agent只追加真实夹具，只读agent审状态可达性。
原Output-only layout实现原地升级为initial layout，不增加第二registry或owner表。

同一组16个canonical initial_backings现在承载Output、PrivateImage、ZeroedPrivate、
typed Stack。Private须完整Init/InitAck、无current page/backing且原window Ready，
才可合成其原record。ZeroedPrivate只接受内核填充的4096B零body，复用同一个intent/
Init/ACK链；当前MM staging和test snapshot均不能向它写入非零payload。typed Stack
为原Private Preserve/带双guard的Virtual请求、Stack binding、DownwardStack population，
当前size与committed_size同为请求pages，未额外扩大reserved容量。

全组准备仍用原AS reservations、按MappingId排序的原views、RP mutation lane与VM
retained leaf ledger。每个页按原identity取同RP；完整准备前零PTE。原complete closed-world
walk核每张retained leaf的唯一record/view/GVA/source/claim、RP pending数与全组页数。
生产入口seal_retained_ordinary_initial_layout先做该全组预检，再对候选完整record集
调用原共享纯seal validator，核原creator/charge、StartupData/Env、窗口/guard、generation、
digest和exact view pager。此后只作assert/expect提交，最后在同gate发布InitialLayoutSealed；
首张PTE后没有可返回错误、HS调用、clock或分配。旧无seal批提交只留cfg(test)夹具adapter。

取消先将原lease标Closing，再完整预检/反向撤回AS/RP/VM/views准备前缀，然后才Private
close或whole-AS D130；已seal则原Unbound creator直接整AS detach。所有live页继续原
唯一D130 cursor，按真实RP identity匹配原Private槽，Output与旧singleton Stack仍走原
各自Release/ACK。新增birth在任一统一record固定集合之后拒绝，已有exact replay在前；
旧singleton Stack有限lane保留到实际wire hardcut时整体迁移，不加新旧翻译桥。

收到的review逐项处理：

| 项目 | Root裁决及证据范围 |
| --- | --- |
| 先前D130/旧Stack路由review | 接纳d04独立有限关闭，原真实mapped Stack共用selector仍None；新typedStack在initial_backings中，走其真实Private owner。 |
| 统一布局可能在Private未Ready时取消死锁 | 逐入口复核后审查者撤回：records/views/reservations建立前已要求所有Private完整Ready，生产取消先unwind再close，不能合法得到该假设组合。未据此复制phase表或增加fallback。 |
| 建议对旧Stack+未安装Output对称拒绝 | 审查者复核后撤回新增限制建议；原pending取消先Close/retire未安装Output再Stack abort，Mapped走D130，维持既有有限合同。 |
| 部分placements旧负控 | 旧互斥改成统一准入后，1/3 slot列表精确InvalidDescriptor；未准备完整set的Output target仍WrongState。显式迁移该合同，不放宽为is_err。 |
| fresh Private VM失败后重试 | 原owner可能已保同AS；fresh prepare和retain允许None或exact同AS，异AS仍拒，继续原MAC/epoch与零PTE rollback。 |
| 首PTE前Entry/TLS边界 | 不增加seal输入；Entry/SP/TLS仍归原InitialThreadPlan/Start，StartupData physical payload不由本Kernel seal重新解析。 |
| 实际MM StartupData容量 | 仍开放：当前CheckedImageLayout仍15image+旧Stack，实际consumer hardcut时必须改为最多14image+StartupData+Stack（有Env则13），RP页同计，不能扩16槽。 |

最终输入696文件，SHA256 `e079d91be02aff3ddce59e5ca31d2a8f888fda209713098809f341f9132878bc`。
原六门及自身source pair稳定：formal1413/0/5旧ignored、default1152/0/4旧ignored，Kernel/MM
RV64、Native load/corpus13/0/1旧ignored与sort11全RC0。新增两个统一API fixture实际通过：
五window逆birth映射顺序、Entry Output RX、真实128B StartupData Output RO/NX、PrivateImage、
ZeroedPrivate、typed Stack双guard；完整五页前零PTE/提交WouldBlock，五个坏seal字段合同
拒绝不动原RP/VM/namespace/HS，合法seal→Unbound五PTE，或三页prefix LA过期自动unwind→
D1300；两分支都完成原HS Release/ACK/retire、Private finish、ASPhysicalClosed、业务ACK及
容量恢复。测试用真实Kernel VM/RP与认证adapter的有限backend模型，不代表实际MM dispatcher、
生产HS硬件或完整unsafe runtime。混合unknown交错未在两新wrapper中另测，旧Private unknown
夹具单独继续通过；不把它们组合声称全混合unknown序列通过。

同一696/e079、715 verification inputs稳定；SYSTEM/NORMAL各新Kernel ELF原53门均RC0。
SYSTEM ELF `03d5f1599dd68df9a7e529b3602608160bc9f340dcc4c011d7c2486f0d2e1927`，
NORMAL ELF `cf63788df7472553a517c7148fc995d3293d23b98840bb75cc45f583e58dafae`。
BSS均30,904,320B（对d04 +8,192B），Begin自身frame19,280B（+768）；max完整runtime
244,688B（-240），原507,904B预算不变。bootstrap仍65,360/65,200B，余176/336B。
实际retained-layout preflight自身2,288B、其walk closure2,928B，不能把另一个closure的0
当主helper0；abort自身384B，Private inspect320B。新增prepare/seal/Private install没有
emitted frame，尚未接实际consumer的资源仍须届时自身测量；restore normalized非逐字相同。

原两次WIP编译缺逻辑连接符的失败日志保留，Root补齐并格式化限定模块后编译及最终
六门通过；不把编译失败当功能P2，也不倒签中间源码完整验证。M1保持开放，下一步是
实际MM全幅创建、wire hardcut、StartupData/grants、AS Move/Start/Ready与新producer/Guest。

### 2026-10-16 Root：共享单页 intent、单步 Provision 与 StartupData 容量

本片Root直接实现Output/Private共用的typed intent和UAccess快照/Write/终局清理，
统一shared StartupData encoder及packaging复用，裁定原HS Write只需同内容幂等、不增加
去重journal，并核定实际创建wire和两次Move的下一接线边界。限定subagent补单步
Provision、MM checked metadata及真实fixture；Root审查改动并统一执行最终门。

| 收到的review或实际失败 | Root处理 | 本片有限边界 |
| --- | --- | --- |
| 混合布局末页Private在真实VM table pool耗尽时的补偿 | 新fixture保留4页前缀，最后slot3 ZeroedPrivate两次ResourceExhausted，核原RP install撤回和原前缀可取消，保持pressure roots直到终局 | 不称Stack专项，不模拟一个错误码代替真实耗尽；原独立focused已有限关闭 |
| Output未知Write必须固定单页且不得与Private争用 | 将原MC单一4KiB body对应metadata改为互斥Private/Output variant；完整快照后未知重试不读sender；成功消费原Write receipt才清除 | 新fixture是原FakeHS发送前Uncertain；尚未证明HS已apply后lostreply，另补真实原HS journal测试 |
| 取消不得因清理另一owner而擦未知body | Private finish、Output retire仅清匹配variant/owner；Output实际Release/双ACK已知PhysicalClosed仍保body，到真实retire才擦除 | 新singleton fixture真实namespace/creator/RP/owner闭合，不改变Source lane或旧FakeHS语义 |
| 新Provision每次最多一个HS效果，必须两侧recheck | 原CacheObject custody推进Virtual Prepare/Commit→Cache Prepare/Commit→逐页Materialize，每call至多1效果，NotSent恢复前态、unknown和postcheck失效保原intent | 真实creator owner fixture测precheck0HS及Prepare/Commit/Materialize效果后gate失败重放；无第二journal |
| 新fixture自身Prepare顺序错误 | 首轮formal1415PASS/1FAIL/5旧ignored保留；Root删去已成功确认Prepare的多余步骤，再测未知→postcheck失败→同Prepare确认，原产品逻辑未改 | 不把该失败改称产品P2，不覆盖失败日志 |
| StartupData独立槽/实际EntryContract | 同次完整checker生成并检查NoEnvironment固定header，MM保原header/整页hash/独立placement，image最多14加Startup/Stack共16，RP容量预计2页 | 仍是原MM pre-Begin metadata；实际Output/AS返回/Start未接，Env不伪装已支持 |
| 静态sort proof指纹失配 | v2第9门原11项1FAIL+2ERROR完整保留；Root逐一审计5文件，确认无新增sort/type/key/recursion、原count上限未增，记录新全文件pin后单跑原11项PASS | 原8个Cargo门和补跑sort分别引用自身source/tool pair，未把v2外层RC1篡成全绿 |

本片已归档源码696项，SHA256
`d035d6a932cfb606c061b6308bc0895876dcb012e9e8d110ea3703a8a9367585`，
相对e079为13项delta、683项相同。目录
`target/evidence/m1-20261016/ordinary-page-intent-startup/verified-source-d035d6a9/`。

Root实际`host-cross-v2`前8门RC0且696输入before/after稳定：Kernel formal
1416/0/5旧ignored、default1152/0/4旧ignored，Kernel和MM RV64 RC0，Native corpus
7/0/1旧ignored及native_load6/0，MM完整452/0，shared StartupData6/0，packaging
boot_root5/0。原第9sort拒绝后，`sort-reaudit.json`记录五文件边界审计，
`sort-reaudit-run`原11项RC0、相同696源码及原helper/test自身before/after稳定。
独立review另保留完整67项compiler/core/proof/source pair，不追绑前一次观察。

`resource-run-v2`外层RC0、696/d035与715项验证输入before/after稳定；SYSTEM及NORMAL
各原53门RC0、cargo fresh=false，BSS均30,904,320B，runtime最大244,688B，bootstrap
分别65,360/65,200B，Begin frame19,280B，对e079数值均相同。仍用原N profiles和HS
reference。这里没有新Native13 MM/assembler emitted资源、实际创建dispatcher的调用
成本、producer或Guest验收；下一实际consumer必须在原预算下重新测量，不扩大栈或pool。

设计中已明确首次Reply AS Move真实发布使原16槽单一payload转AS custody，随后
StartPrepare第二次Move转执行生命周期；MM cancel/死亡不能误删已移交payload，
StartFailed/Live退出须在原D130单游标消费Output Cache/Private Preserve真实释放。
这些仍是下一实施接线；Native19/MC7旧有限Stack→Cancel路径继续仅属旧证据。
完整创建wire/AS Move/Start/Ready/exit/自身producer13/Guest及M1目标仍开放。


### Oct16：Root 实际 creating / Prepared 接线在制审查台账

本轮在 d035 已验证基线上推进实际15-word op9、MM complete checked layout、
136B immutable metadata Buffer 与唯一 AS 两项 Move。d035 的生产/资源证据只属于
原取消链；新 payload、caller 与 PM Endpoint 的 emitted 成本、同源 hardcut、整机
producer13、Guest 和 M1 仍须重新验收。当前源码为在制，不能把早前 Native19
工件或单个机制片的通过投射到当前整树。

| 审查项 | Root 处理 | 当前验收界限 |
| --- | --- | --- |
| 双 Move 重查误用 Source singleton helper | 保原 singleton==1；新 pair helper 整批 count==2、来源/对象互异，再逐项核原 escrow/reservation。 | 独立 isolated-pair-mechanism 原三方法通过；Root 当前 c4 专项2通过。三次早期编译失败原日志保留，未称整树通过。 |
| Reply 观察者预先关闭 | typed publication receipt 仅由原真实 result publish 铸造；在 terminal 同步 abandoned release 前提交原 lease owner stamp。 | count-only IPC 夹具通过；真实 lease/跨 MM death/unbound D130 新夹具另验。 |
| Output Prepare namespace barrier 未 settle | 每次原单 effect Provision 返回后按真实 custody settle；unknown Prepare 保留 pending，known custody 才清。 | 原 namespace/下一 Output/Private/取消退款组合夹具已加；最初漏 test attribute 导致0 tests 的结果保留，不算PASS。 |
| descriptor Snapshot Close 未证即重建 | 沿原 MM fatal Close 合同；action失败也先Close，Close失败优先，不把它当 action WouldBlock 重试。 | 新专项已写，尚待同源执行。 |
| 取消后缓存 Prepared 重放 | fastpath 复用同一 prepared_result 门，拒 cancel/ack/terminal/Transferred、rejected Source tail 和 Source 数量漂移。 | 新负控待同源执行。 |
| Private Window / Output Seal fresh gate 位置 | Private namespace preflight 后结束 mutable Control 借用，再取 fresh gate；原 Cache Seal 抽同一 core，在全页验证后紧邻 HS 执行 pre/post callback。 | Seal pre拒0HS、post拒保持uncertain/原RP及exact replay专项待执行；callback不回借 mutable Objects/Resident/Boot aggregate。 |
| ORDINARY-PREPARED-STACK-SP-01 | MM 的 SP offset 改 PAGE-16，保持16-byte对齐且落在实际RW Stack内，保原 high guard/PTE校验。 | 原单页 PAGE offset 反例保留；fixture 首个OperationDenied未捕获具体PC，不能倒称唯一根因已动态定位。 |
| ORDINARY-PREPARED-HANDLE-IDENTITY-01 | 删除 userspace RawHandle→AS arena selector 的跨域解释；Kernel原 proof核 as_cap.object 与metadata arena，StartPrepare再解真实本地句柄。 | 合法本地slot/gen与arena不等的正例已写，实际consumer待编译执行。 |
| ORDINARY-PREPARED-LA-CLOSE-01 | child LA与owner保留至同一 PM Invocation 已关闭且 Started/TargetFailed 合同已知；admission refusal/unknown不关闭LA。 | 保原 staged/Prepared permit Close guard；新的状态门单测待执行。 |
| AS owner D130 接点 | 同一原16槽payload持logical owner；AS Close只置closing。原lease机械借出/归还，Output/Private依原D130 cursor消费真实Release并等原ACK，随后才退backing/AS。 | unbound fixture、真实published/StartFailed bind、原D90 receipt与全部实际caller分别验收；不能用绑定helper定义代替调用。 |
| Seal发出AS handle后MM取消 | 从原MM实际表按exact AS object查唯一已发cap并typed Close，再原取消；覆盖丢Seal回复，不靠MM保存raw值。 | 原generation复用前零旧cap与MM death联合路径尚待测试。 |

Root 确认普通启动仍由 assembler 进行原 LA StartPrepare、PM 消费 exact permit。
当前 PM 原表与bin只有BootServiceSet消费链，故新增一个机器批准的本地固定 Endpoint，
仅允许本代 approved Assembler→PM 的单 StartPermit Move，无新 registry/provider reader。
M1 PM provider追加到原clock之后；Assembler client固定slot6，保原SYSTEM issuer5，
NORMAL slot5为空。原 C3/C4工件不因此获新 Endpoint。PM协议/client/consumer候选不能
代替 kernel typed IPC terminal、普通 StartCommit/Fault views publication、真实普通
current/VU/Ready/exit/D90 接线；这些门在完整终局 composite 前保持拒绝。

### Oct16：Root 联合验证与动态 child 域裁决（续）

Root逐项审阅review并直接接线：原`commit_start`复用同一提交core，增加不可失败
auxiliary回调，在Process Live/Thread Ready发布前消费原Fault AS槽的retained views。
views的临时lease仅由Fault authority从原槽exact identity投影，不返回给用户、不另存
payload；原creator/key、DraftBound Process、seal digest、LA、target context全部先核。
真实MM双Move→TakeResult→StartPrepare→StartCommit的机制夹具已通过，重放Commit
不重复publish；这尚不是PM生产StartCommit caller或新Guest验收。

动态child从原Lifecycle ExitPending/Reclaiming记录只读枚举，不写入Boot root ledger。
新Live idle driver在原backing cleanup之后、root/MM退休之前推进真实D130和原owner bind；
backing齐备后复用原published D90 finalizer，再record真实AS closure、retire原lease，
原Oct16曾错误地由机械owner ACK completion；该假设已在Oct17第7a项依据D130-K撤回，当前保留CompletionPendingAck，等待真实PM日志/ACK。普通StartFailed的未发布rollback当时保持独立开放，
带IPC/device义务的动态child也仍需其真实receipt驱动，不能用empty-table目标代签。

| 新review或验证失败 | Root处理及证据界限 |
| --- | --- |
| published bind caller是否缺失 | 接纳review更正：原D130 commit后已有exact bind caller，但selected只有canonical roots；未把两域差异伪造成新增P2。新dynamic caller另行接入和验收。 |
| dynamic finalizer遗漏completion ACK（历史裁决已撤回） | Oct16曾将机械owner同gate ACK视作修复；Oct17第7a项复核确认其违反D130-K，现已删除普通进程kernel提前ACK。资源关闭后保留CompletionPendingAck，真实PM须先写DeathJournal再exact ACK，相关交付独立开放。 |
| Consumed permit只准Live关闭 | 原PermitSlot的observation_open/target_finalized和retained StartFact继续承担权威；ExitPending/Reclaiming可按exact identity关闭，finalized不依赖可被覆盖的process completion tombstone。Aborted缺issuer/epoch，未据其猜ordinary授权。 |
| ORDINARY-PM-COMMIT-DEADLINE-01 | 已知未执行的syscall attempt DeadlineExceeded/ClockEpochMismatch清该attempt，保同permit再读clock；unknown/畸形结果继续exact-call replay。补unknown→旧attempt过期→同permit新deadline取回cached Started的真实PM状态回归；v2 C4 14项/M1 9项通过。future ordinary生产dispatch必须将LA ceiling失效引发的target abort编码成TargetFailed，不能把已作用的内部DeadlineExceeded伪装成可刷新请求。联合typed分流未验收前此P2仍开放。 |
| Wait terminal误推TargetFailed | fresh/replayed两分支均进入同permit Commit解析winner；不提前Close/Reply。terminal混合Commit/Abort/Unhealthy，旧Boot tag2不能单独证明普通StartFailed；新增状态测试已执行。 |
| 历史C4 PM缺KernelCallSuccess | 补齐共同cfg的import；保留no-m1 C4真实配置编译，未以增加m1 feature规避。旧C4 roster后没有ordinary provider，测试恢复原idle；重复yield亦恢复原合同。 |
| assembler RV64真实编译失败 | ORDINARY静态槽按原UnsafeCell/RefCell方式访问；本地64次PM推进预算不跨crate读取私有heap常量。原缺profile编译请求另补真实已有N include，仅作编译输入，不代签新机器。 |
| 旧MM cleanup测试仍期待prepare自动Closing | 保新正常创建语义；测试明确先选abandoned cancellation再核原cleanup，保留初次37PASS/1FAIL日志。 |
| namespace新测试顺序及pool基准 | 先核原单effect实现，测试改Virtual Prepare→Commit再Cache Prepare；pool基准移至Begin分配前，保留两次原失败。无产品流程放宽。 |
| permit generation错误码断言 | 沿原map_permit_locate_error合同改StalePermit，正负两项已通过；不声称因此真实Move已可达。 |
| shared topology旧hash pin | SYSTEM Assembler记录数从6变7改变原测试preimage；保精确hash断言并迁移pin，实际PM policy另由packaging审批负控验收。原518PASS/1FAIL保留。 |
| packaging完整门18项ApprovalMismatch | 新PM interface ID与ProcessSelf同值但属于不同handle domain；trigger改为endpoint-shaped或保留resource key，再走原exact审批，后续逐kind matches_publication不变。legacy7/11 fixture保原表/root+1，M1 4/9保root+2。完整原门203PASS/0FAIL/23旧ignored，原185PASS/18FAIL日志保留。 |
| Kernel既有MM bulk源码保护测试 | descriptor现先区分Prepared两Move，再保原bulk optional delegate；迁移定位锚点，原不Close bulk source、只Close descriptor的断言不删。原formal1503PASS/1FAIL后，完整formal1504PASS/0FAIL/5旧ignored、default1159PASS/0FAIL/4旧ignored。 |

原stable focused各次结果逐份保留于
`target/evidence/m1-20261016/ordinary-prepared-owner/`，任何外层RC1均未改写为全绿。
当前联合完整Host/RV64门在执行；没有Native20/MC8/SystemMemory新版本hardcut、
新13根producer、实际emitted资源或新Guest结论。M1仍开放。

独立review对706/`1f7dce87`另封PM M1 9项、C4 11项和原RED oracle转绿，
Kernel九个exact方法各1PASS；其新Start/views分支当时仍提前return，明确不签dynamic
终局ACK。其`ORDINARY-PM-PROFILE-CHECK-01`仅配置/有限工程项关闭，期限项仍待
LA terminal与actual PM联合分流；Root沿用这一区分，不把对方closeout写成M1 closeout。
后续Root两片PM修复及Live authority终局扩展引用各自新source/test pair。

#### 当前有限联合回执：706 / c41354e7

`joint-v12`原11门全部RC0，706项compiler source map before/after完全相同，SHA256
`c41354e7db44c3f95d11ce1954147237d666f896fdaaecdf638a07a7ed6a3daa`。
Host无过滤：shared519、runtime-native75、system-services456、Kernel formal1504/
5旧ignored、Kernel default1159/4旧ignored、PM C4 14、PM M1 9、packaging203/
23旧ignored，共3939次通过执行、0失败、32旧ignored。Kernel、MM+Assembler、PM
三组RV64 check RC0；Assembler使用既有N profile只作编译include，不宣称新producer。

Live测试现已实际执行原Start/Freeze/D130，按同一cursor完成2 Output与3 Private
Release/ACK，再原published D90 finalizer、记录真实closure、MC payload退役、ACK
completion，并实际`allocate_draft`核同Process slot/generation+1可用，页表pool及
leaf attachments返还。首轮2a936 fixture漏Close导致`NotSent(WrongState)`原件保留；
生产`boot_runtime::close_ordinary_output_owner`本来先Close再Release，fixture补齐同一步，
未放宽产品guard。独立c413 exact1PASS已复核这一完整authority tail；不代签AS slot
再次分配、unsafe production idle driver、PM生产wire或Guest。

原sort门另核七项SOURCE变化与Audit的system_boot变化，原type/key/count和递归
公式不变；Root补四项实际MM/assembler caller closure全文pin，保持无新豁免。
原11测试通过，审计与Root裁决在`sort-reaudit/{audit.json,root-decision.json,tests.log}`。
新增endpoint domain问题按独立review登记`ORDINARY-PM-INTERFACE-DOMAIN-01`有限关闭，
保旧positive RED与新五项正负PASS；legacy11仅fixture已恢复，不虚称新11负控执行。

源码、逐命令请求/日志和原失败均在
`target/evidence/m1-20261016/ordinary-prepared-owner/`；冻结副本为
`checked-source-c41354e7/`。Root有限回执`root-closeout.json` SHA256
`be833faefd7558bc379e0645969be87755487a2ea8ab13c06789f36a93c7271c`，明确
`m1_complete=false`及无新Native producer/Guest/emitted资源结论。下一顺序固定为
ordinary StartFailed未发布rollback、真实typed Permit IPC/PM terminal分流、普通
current/VU/trap/exit，再整体hardcut/producer13/资源/Guest；原开放项不提前勾选。

### Oct16：Root 普通 StartFailed 与逐条 review 裁决（续）

Root 控制实现顺序：普通 StartFailed 的 AS 实为 `DraftBound`、Fault views 未发布，
先闭合此域原 D130/D90，再开放 typed PM IPC。保持原16槽 creator lease、原 Fault/RP/VM
reservation 和逐 backing cursor，无第二 owner 表、Boot ledger 行或平行清理 journal。

| 收到的审查 | Root 处理与验收界限 |
| --- | --- |
| StartFailed 不能套 Live Frozen D130 或 Boot rollback | 从原 ASOwned lease、DraftBound/seal、真实 Kernel StartFailed TermFact、原 Aborted permit 联合铸造私有物理回收 witness。Fault 仅对 exact typed witness 接受 Lifecycle key；generic None 门继续拒绝。新增无 Boot 字段的 `OrdinaryUnpublishedRollback` closure，旧 tags0/1 不变。 |
| Aborted 缺 issuer/epoch，不能按对象 selector 放开 Close | 在同 gate 的 abort commit 从原 Prepared 槽 exact identity 捕获 issuer，沿原 plan 保存 epoch，写入 Aborted 并由原 recycle 保留；物理 witness 与 finalizer 均核 same assembly、epoch、LA/rev/parent/launch。观察关闭用原 open/finalized 两事实，未 finalized 必须核真实 StartFailed TermFact；finalized 使用 captured identity，不依赖可替换 tombstone。 |
| 观察关闭不必一律等待 D130 | 接纳独立 review 澄清：可以先关闭唯一 observation，保留原 Aborted 槽直到 target finalized；两事实齐备才 recycle。Close 不释放 backing、不制造退款或 physical closure。 |
| prepare 受阻后误走 unbound cleanup | Root 将 lease.closing 的发布移至实际 D130 commit 后，与 compact rollback receipt 同 gate 保存。此前 begin_reclaim/Output Close 为可重试单调 intent；prepare 失败保留原 views/PTE/RP，不让 backing driver 提前选择此 lease。 |
| HS unknown 后不能由 Vacant Fault 槽重造旧 views receipt | 原 Fault custody 实际 rollback 后，把 exact digest/count/closure digest 存回原 lease；后续 Release/ACK 和 finalizer 复用它。没有从 selector 推断旧 lease 或把物理 provenance 当 IPC outcome。 |
| finalizer 线程与闭包义务 | 要求同 Process 恰一 Frozen thread、空且 quiescent 原表、真实 IPC/device receipts（若有义务）、terminal Fault、原 resident/AS closure 及全部 backing ACK；同 gate 写真实 closure、completion，记录回原 lease，再 MC 退役。原检查点曾把机械owner当作可信 completion ACK，该假设已在Oct17第7a项撤回；普通进程保持CompletionPendingAck，等待PM先写DeathJournal再exact ACK。普通 child LA 不借 Boot LA 撤销路径。 |
| failure status:u64 不保证 canonical 非 Success | Root 将候选内部 API 改收 `KernelStatus`，Success 在任何转移前拒绝；测试改真实 canonical 状态。实际 PM wire 的 post-effect LA deadline→TargetFailed 分流仍开放。 |
| host 非测试 cfg 编译缺方法 | 不扩大实际 helper 的 test/RV64 域；其他 host 如遇待清理 key 明确 WouldBlock。新增真实 no-test C4 lib check，保留最初失败日志。 |
| c413 实际 Native 资源与 MM 先死交错 | 接纳独立有限补证：两 role 正式 ELF 各原53门通过，BSS30904320、root deepest244720；MM 先死 c4-only test overlay exact1通过。其源码/profile/input pair 仅属于 c413，不能转移给本轮新增字段/finalizer、最终 PM wire 或新 Guest。 |
| ORDINARY-STARTFAILED-BOOTSTRAP-BUDGET-01（P2） | 接纳独立59e56de9实际ELF失败：SYSTEM bootstrap65632>原65536，超96、较c413增272；该role runtime51项通过但restore-prefix门未执行。NORMAL原53项通过，两role BSS30904320不变。原FAIL保留于 `os-review-ordinary-finalizer-20261016/native-budget-independent/`；Root最小修复后706/e4af4ec9两role正式ELF原门各53PASS，bootstrap恢复65360/65200，在此源码/profile范围有限关闭。原限额/profile/检查均未放宽。 |

首轮本片联合 `ordinary-start-failed/joint-v1` 在706/2029a8d8稳定 source pair 上12门
全部RC0，Host3944次通过/0失败/32旧ignored，含 formal1507/default1161 及 no-test
C4 lib、三组 RV64 check。真实 StartFailed fixture 实际期限 abort→declare_exit→D130→
2 Output/3 Private Release/ACK→普通未发布 finalizer→MC退役→completion ACK 已执行。
早期缺字段/host cfg 编译失败和 fixture 漏 Private Close 的失败原日志保留。
此回执早于新增 canonical status 与阻断/unknown 补测，后续源码须另作同源验证。

bootstrap增272全部来自未改源码的 `rollback_ledger_owned_prepublication` frame
33424→33696。其16项 `PreparedLedgerOwnedRootRollback` 因新增 AbortPlan.issuer
各增16B；独立实际asm量到array stride1576→1592，总增256B，原局部copy336→352。
Root删除中间plan的冗余issuer，在 `commit_prepared_abort_state` 开头从同一Prepared
槽 exact slot/gen/process/epoch/launch/authority 捕获，保留 Aborted issuer/epoch。
同一operation的permit不能被自己的InitialHandle staging消费，故既有table abort在前
不破坏此捕获线性化点。原Boot全批preflight/rollback计划、最终校验callee及预算均未改。
706/e4af4ec9已冻结；`joint-v2`原12门全部RC0、source pair稳定。Host仍3944次通过/
0失败/32旧ignored，no-test C4 lib及Kernel/MM+Assembler/PM三组RV64 check均通过。
`resource-run-v1`对同源实际生成SYSTEM/NORMAL正式Kernel ELF，两个原53门全通过，
bootstrap65360/65200、restore-prefix0，BSS两者30904320（较同role原N增241664）。
760项编译/工具/profile/原gate/awk fixture等输入前后稳定；使用原N profile及HS reference
只作本片实际Kernel资源验收，不签新整机producer、HS硬件或Guest。

真实StartFailed fixture新增原Fault typed reservation阻断：早期custody拒绝保持ExitPending、
lease未Closing、cleanupExit未设置、原views/PTE/RP及rollback fact不变，解除marker再detach。
这是实际早期门拒绝，不能称已覆盖begin_reclaim之后的prepare失败。detach exact replay、
backing未齐备时finalizer拒绝、真实model HS Release回复丢失后same request重放与最终
receipt全等均通过；completion第三kind/details与原Fault fact精等，原Process槽实际
generation+1再分配通过。model回执丢失测试不代签跨生产activation/真实HS故障恢复。

逐帧对照 `resource-run-v1/comparison-vs-59e5.json` 证实两role原Boot rollback
frame恢复33424（从失败版33696减272）；新ordinary StartFailed runtime finalizer及
prepare/commit/validate均有实际FUNC/SIZE并从原generation-progress根可达。两role
runtime最深根现为248400，仍在原507904 token限内；这仅证明本片linked资源成本及
静态可达性，不证明新Guest执行。Root有限回执为
`target/evidence/m1-20261016/ordinary-start-failed/root-closeout.json`，M1完成标记仍false。

typed IPC 下一接点仍采用原 Invocation reservation：未 Receive terminal、已 Receive
PM owned handle、Consumed/Aborted observation 分域处理。generic ObjectAccess release
无 caller/Invocation/phase，不能仅按 StartPermit selector 静默 abort；当前公共门保持关闭。
pre-effect request deadline 的 raw Err 与 post-effect LA terminal abort 的 typed TargetFailed
必须按发生阶段/真实终局事实分流，不能按相同 KernelStatus 猜测。Native20/MC8、
新13根producer、最新 emitted 资源及 Guest 尚未完成，M1保持开放。

### Oct16：Root typed Permit IPC 架构接线与 review 逐项处理（进行中）

已验证的 e4af 检查点提交为 `b9196fef8cbe0161d8808a9a1981108e48736073`。
Root 再次逐项检查该 commit 的706个 compiler input blob，字节数和 SHA256 全部等于
冻结副本；后续 IPC WIP 未混入。独立 review 文档追加由其维护者提交 `caaaffa`。
本节由 Root 维护，不替代独立 tasks/progress/capacity/impact 四文件。

Root 继续持有架构决定和生产入口开关：原 PermitSlot 是生命周期事实，原 Invocation
reservation 是未 Receive 的唯一 custody，Receive 后是 provider 原 publication table
的唯一 Occupied observation；原 MC creator lease 是物理 backing owner。Close observation、
IPC terminal、target finalization 是不同事实，不能靠 selector 或同名 status 相互推导。
生产 Move 入口尚未开放，generic StartPermit Request/Result transfer 门保持拒绝。

| review / 问题 | Root 裁决与当前处理 |
| --- | --- |
| ORDINARY-PERMIT-REVOKED-CLEANUP-01 / P2 | 接纳：首次 Move 和 StartCommit 保留当前 LA/parent 严格授权；请求发布后的 Cancel/deadline/provider death 依据原 Permit/Process/AS/epoch/Invocation custody 清理，不再要求旧 LA 当前 live/rev。真实 epoch 更新后 Cancel、revoke 后 Cancel 已执行到原五 backing D130/finalizer/MC ACK。独立复验及完整生产路径结论仍开放。 |
| Proof 必须先于两表 escrow；绑定实际 Invocation | Life 先只读铸造 exact source/raw/target/assembler/endpoint proof，原 IPC allocator 后绑定实际 Invocation；同 gate 分别重验 Life 与真实 Escrowed/Reserved 槽，不造占位 Invocation、不用影子表。 |
| canonical StartPermit grant 是零 marker | typed Move/Receive 仅接受原精确零 bounds、零 revocation observation grant；不借普通 use/deadline grant 校验使其变成另一个可衰减权限。旧 generic grant 路径未放宽。 |
| 未 Receive terminal 不可 generic release 静默 abort | 实际原 request_release token 先经 Life 零 staging failure cut 产生真实 TermFact，再移除该 Reserved observation，再提交原 IPC terminal。Cancel/transport/ProviderDead 的窄 typed preterminal 要求 exact Invocation/status/post-table-snapshot receipt；仅 None 不足以证明清理完成。 |
| bounded Receive 前缀必须整批先验 | Root 接入整批原 request_release preflight；同 gate 逐项消费原 token，原下标 receipt 对应原 terminal 的 Invocation/status，最后 snapshot 必须精等。原 FIFO/readiness/delivery/core 重验仍执行；未增 registry/journal 或 blanket skip。生产 PM provider 路由仍待整体接线。 |
| 已 Receive Occupied observation 的 Close / PM D90 | 新窄 publication-owned composite 核 actual owner/raw/唯一 handle/snapshot。Prepared 原 AbortPlan→真实 StartFailed TermFact→机械 observation Close；Consumed 只 Close；Aborted 复用 captured issuer/epoch，target finalized 后不依赖被覆盖 tombstone。Root 外层仍须绑定 retained ordinary lease，不允许按 PM 或 permit selector 广泛调用。 |
| StartCommit 失败阶段分流 | Life wrapper 只把本次真实 Prepared→Aborted+StartFailed 归类 FailurePending；它不提交 Started、不发布 Fault views，也不是可直接返回的 wire TargetFailed。原 CommitPlan 仍须与真实 Fault publish 合并；pre-effect request deadline 保持 raw Err。生产规范 hardcut 和实际 PM 分流仍开放。 |
| 首轮新测试 HandleTableFull | 原 Host World 仅4槽，真实 LA/Process/Permit 加 Endpoint/descriptor/Invocation 不够；只将 Host 原 publication table 改8槽。原独立 HandleTable<0>/<1> 容量失败测试照常通过；产品槽数和 guard 未改。后续 fixture policy digest 必须等于 actual Endpoint publication 的0xA5，原错误日志保留。 |

已执行新8项真实 typed core 回归，及 system_launch_tests 全80项均通过；覆盖首次撤销
LA拒绝、原 Move/Receive/StartCommit Live 尾、Cancel、撤销/epoch 后 Cancel、Receive
期限 prefix、Prepared owned Close、Consumed owned Close。所有成功物理尾沿原2 Output/
3 Private Release/ACK、D130/finalizer/MC退役/ACK及Process槽 generation+1；不冒充机器
批准 PM 或生产 provider 授权。第9项实际 ProviderDead 及本片 formal/default/no-test C4/
RV64 同源验证正在运行，结果另记，不由之前 e4af 的资源门代签本片。

本片生产钩子新增原 PM D90 未 Receive request 的窄 ProviderDead 分支，先原 wake
admission，再 Life custody清理，再 original ProviderDead terminal；已 Receive 的 owned
handle、完整 Reply/transport、PM current trap、普通 child current/VU/trap/exit 尚待闭合。
Native20/MC8/SystemMemory6、最新13根 producer、emitted资源与Guest尚未完成，M1仍开放。

本片 `ordinary-permit-ipc/joint-v2` 已冻结707项，SHA256
`bff6f1dd76c02d7bf02f0386293ea7a7d6885be1b66f35e9d77a0eaab4d09f4d`；源码前后稳定，
Kernel formal1519/default1164 全通过（原5/4 ignored保留），no-test C4 lib与RV64 lib
check均RC0。含新增第9条真实 ProviderDead→original D130尾，原Endpoint Closing/queue
reference drain及重复finish/Close均验证。前轮joint-v1两个Host全量通过、no-test C4
因Root新增调用漏同域cfg失败，原日志保留；只将该调用限在原helper的test/RV64域，
上述joint-v2四项重新联合验收通过，未扩大helper域或跳过no-test检查。

Root逐条复核审计子任务的Cancel“双释放”结论，确认误报：当时代码已从同一个
CancelAttempt `take_request_release` 移出原token，不能拿prepare时Some推断commit仍有。
审计方已纠正；Root额外让typed preterminal显式消费receipt，核exact Invocation/status/
post-table-snapshot与原terminal重验后直接原IPC terminal，避免把None当终局证据。
新资源成本不继承e4af，现对上述同源另跑原SYSTEM/NORMAL两role正式ELF及各原53门。

上述typed片已提交 `bf85688`。同一707/bff6f1dd实际SYSTEM/NORMAL release Kernel ELF
各原53门全PASS；bootstrap65360/65200，原65536限额未改；restore-prefix0，runtime51
最深248400/507904，两role BSS30904320（较原N增241664）。761项源码、工具、原gate、
原role profile/HS reference及辅助fixture输入前后稳定；两个ELF均来自本次实际compiler
invocation（cargo fresh=false），实际dep-info包含各自原profile。该结果只签当前仍关闭
生产Move入口的linked candidate，不签后续开放路径的成本/可达性、PM成功或Guest。

Root有限回执 `target/evidence/m1-20261016/ordinary-permit-ipc/root-closeout.json`
SHA256 `388ca1df16f7d924cf6f8602d33f4e2ac6cf375bceee4856a9d63536ed01e3e8`，
核HEAD的707个input blob与本片冻结图逐字节一致。formal/default共2683次通过执行、
0失败、9旧ignored；C5及cutover strict validate均RC0。所有早期编译/fixture失败均保留，
没有安装依赖/devbox、读取私钥或修改独立四份review文件。`m1_complete=false`。

### Oct17 Root：逐条 review 与 PM 已消费 Reply

`ORDINARY-PM-REPLY-TERMINAL-01` 按原 IPC 消费语义窄修：caller Cancel 已赢时，
authenticated losing Reply 仍消费唯一 Reply，formal/SDK canonical 返回
`Kernel(AlreadyCompleted)`。PM 首次 Reply 和 exact replay 都据此结束当前请求，
继续 Receive。StaleHandle、noncanonical AlreadyCompleted、未知 status 与非空成功
仍保留原 call；不能据这些结果猜消费。两新增测试使用真实 SDK result decoder，
走原 Wait/typed Commit/Close/Reply，并核 unknown 精确重试。

该历史检查点在 PM 空 Receive 的 WouldBlock/deadline/epoch no-effect 重试前执行原 Yield，
允许其他 Ready roots 被调度；没有其他 Ready 时仍可选回PM自身，不能据此证明idle reclaim前进。
这处空Receive忙轮询已由 Oct18 Endpoint Wait 窄修接续，见下节证据。实际 C4 PM Host16项与 M1 PM Host10项均
RC0，包含真实 SDK losing Reply 和 empty Receive Yield 控制。回执位于
`target/evidence/m1-20261017/native20-hardcut/pm-reply-terminal-result.json`
（SHA256 `1732fe4031eabfe298b6f529b5e2835e1de6294ebfe1bf59718b22cbf9aab5ec`）。
此为 PM 单独回归，未签 Kernel losing Reply 联合执行或 Guest；独立旧片反例保留。

Root 决定下一同批 hardcut 为 Native20/MemoryControl8/SystemMemory6；Requirement v4
framing/domain、Native ABI v2、Startup2 与 MM Entry5 的编码未变，不额外升版。
生产普通 Permit 的 Move/PM Commit/Wait/Close/Reply 正在联合接线，动态 child 的
scheduler/current/VU/trap/Exit 仍须沿原 Lifecycle/AS owner 接通，不能加入 Boot root
roster，也不能要求 PM 仍持已关闭的 permit 观察者。最新13根 producer、实际成本与
Guest 必须使用新同源证据；M1 未完成。


### Oct17 Root：Native20 生产接线同源 checkpoint

本批按 Root 的 owner 边界接通普通 Permit 的实际 Move、PM Receive/Wait/Commit/Close、
Reply 与原 reservation/owned cleanup。保留原 Life、MC、IPC、WaitCore 和物理回收游标，
不建立新的 permit/运行身份/终局 registry。Native20、MemoryControl8、SystemMemory6
同批切换；旧 C3 profile 和 framing 保持冻结，细则见当前 Native20 接口文档。

逐条 review 处理状态：

| review | 本批处理与验证 | 保留的验收边界 |
| --- | --- | --- |
| ORDINARY-PM-REPLY-TERMINAL-01 | Cancel losing Reply 的窄修已提交82eaa78；真实 ReplyCommit 在恰好 deadline 被消费时统一返回 canonical AlreadyCompleted，内部 Invocation deadline winner 不变；超过 deadline 未消费时，PM 关闭原 Reply observation。实际 IPC deadline/Close/ref drain 与 PM SDK/serve 回归均通过。 | 独立 review 新指出 unknown Close 后槽位复用为 Reserved 的代际判定仍可能卡住，单独修复，不据本批绿色关闭该 P2。Guest 尚未验收。 |
| ORDINARY-PERMIT-REVOKED-CLEANUP-01 | 实际 retained owner 验证不重新授予 LA；原 PermitSlot 持 WaitCore source，真实 Terminal/destroy 先于 observation release。原 Cancel/Receive deadline/ProviderDead 和 PM D90 的 reserved/owned 清理接同一 composite。 | 独立六项真实 core 证据仅覆盖有限机制；完整生产 PM trap、物理 D130 和 Guest 不能据此代签。 |
| ORDINARY-PM-COMMIT-DEADLINE-01 | 外层 attempt deadline/epoch 拒绝保持 raw no-effect；实际 LA abort 固定真实 StartFailed Term，才返回 typed TargetFailed；Consumed 重试保持原 Started，不重发 views。 | 保留真实机器执行验收。 |
| ORDINARY-AS-MOVE-PUBLISH-01 | 首次 Move 和 StartPrepare 保持原 AS-owned payload、真实 capability publication 与 Fault views 顺序；无新 owner。 | dynamic current/scheduler/Exit 及整机物理回收尚未闭合。 |

`target/evidence/m1-20261017/native20-hardcut/joint-v4/` 冻结708项，SHA256
`7803ae6faefed521fa46cb8e9db1034c024b0121ff498c58f0199bf18490edd6`，前后稳定，
16组全部RC0：Kernel formal1522/default1165（原5/4 ignored），Shared default324/
all681，Native core11/runtime75，PM C4 17/M1 11，Services两配置各456，Packaging
两配置的完整 library/integration/fixture 组及 Kernel/MM/Assembler/PM RV64 均通过。
历史失败均保留：遗漏旧 wire fixture、独立 Ready 编码遗漏 C4-MM SM opset、旧 handle
count、测试引用计数及旧 MC revision 断言逐一更正，不减检查、不从失败输出抄新 pin。

独立编码先重现 Native19 旧 pin，再计算 Native20 Requirement、topology、root revision
和14项 Ready aggregate。最终 Ready digest 为
`a1ec9c507205a1ced4a92259c64c8f2cd804f60483ba3f9ac47006b31550c9f2`；SDK仅用来逐项诊断。
最终 Shared/runtime-native 源确定后，用原四个 fixture producer 重跑 v2，86个原输出
按收据安装。content两次构建的自身份相同、provenance attestations保持各自来源。
原 SDK machine export 同步 catalog 与四个真实身份。两个临时 rust-build Cargo树在
完整记录后清理，只保留两份通用 host/kernel cache；没有安装依赖或读取私钥内容。

`resource-run-v1` 使用同一708项源码和762项固定输入，SYSTEM/NORMAL实际 release
ELF各原53门全PASS；bootstrap65424/65264（原65536上限），runtime最深248432/
507904，restore-prefix0，两role BSS30904320。前后所有输入稳定，cargo fresh=false，
实际dep-info含各自原profile。原N profiles/HS reference仅为本批成本候选输入，不能
冒充 Native20 新13根 producer、动态路径最终可达性或 Guest 的验收。

下一实施门由 Root 收拢：用原 AS-owned lease、StartFact、Live AS/Thread 证明动态
运行，不要求 PM 继续持 permit 或 LA 仍有效；动态 D90 不写假 BootRoot row，保持
同一终端 scratch/stack 与真实 IPC、D130/ACK/MC retirement 顺序。M1仍未完成。


### Oct17 Root：review 的 Reserved ABA 与已知 Permit Close 重试

独立 review 新反例已落实到原 HandleTable locator：已关闭 Reply raw 的槽位被真实
跨表 Move 复用成 Reserved(g+1) 时，旧 g 返回 StaleHandle，不能退化为 InvalidHandle。
只比较严格较老 generation；同代/未来猜测仍不可见，不解析新对象、不释放新引用，
不扩展 BootStaged/SelfStaged/SourceReserved。原真实 issue/Close→跨表 prepare/publish/
deliver 回归覆盖两个 reservation 阶段、错type/未来raw和最终delivery；不用手写Slot。

PM 已有 typed Started/TargetFailed 后的 unknown Permit Close 也须 exact 重试：canonical
StaleHandle只证明原观察者已不存在，保留原typed结果进入Reply。Reply阶段任意Stale、
fresh Close错误、noncanonical结果均不作成功。新SDK回归覆盖两种typed结果和非规范
Stale负控。PM C4完整18项、M1完整11项及RV64均RC0，详见pm-known-close-v1；Kernel
代际修复的联合结果另记。此两项修复不签Guest，不在本批增加query/journal/新操作。

本片Close修复冻结708项，SHA256 `c443fb4db1d617e6d1a1d027cd8bde7f1437e2ae867f7228312572dadd93bc1c`，Kernel formal1523/default1166
（原5/4 ignored）及no-test C4/RV64均RC0。原SYSTEM/NORMAL实际ELF各53门通过，
bootstrap 65424/65264，runtime最深248432/507904，restore-prefix0，BSS30904320；
762项输入前后稳定，范围仍为原N profiles的候选成本。记录位于native20-hardcut/close-aba-v1。

### Oct17 接续：rootless D90 实际执行测试

从`766ff730`按handoff先补原Life WIP的组合执行测试。原genuine transfer fixture使用
实际child ThreadKey，WaitCore从2对齐World的32槽，同步原IPC prepared/outcome/wake类型。
8项场景直接执行rootless prepare/revalidate/in-place commit，覆盖真实provider/wake、
sticky IPC、SourceReserved缺覆盖、AlreadyClosing/漂移拒绝、MM死亡及Kernel Fault。
原同一EndpointArena/WaitCore继续取得真实IPC receipt，走D130、五页backing Release/ACK、
published finalizer、MC retirement与completion ACK，并验证原Process槽generation递增复用。

完整formal-m1 lib无过滤1532pass/0fail/5原ignored，16项原transfer测试保留；600项公开
构建输入运行前后稳定，除该测试文件外599项与交接点相同。原HS有限adapter的Host机制
证据不代签实际HS/Runtime/Guest；未改产品或预算。失败历史和精确收据见
[rootless D90执行测试](evidence/20261017-rootless-d90-execution-tests.md)。
下一步仍是handoff的Runtime物理provenance与动态scheduler/current/Exit接线，M1保持开放。

### Oct17 接续：Runtime 物理 owner 校验

从`a2271067`完成handoff第1项的只读owner helper。MC通过原AS object exact-generation
lookup、Life live proof和private creator的四字段lineage联结原Active/Revoking控制事实；
不新增BootGeneration字段、identity encoding、owner表或角色授权。Runtime wrapper读取
原ledger retained MM Ready事实，在Active/Unhealthy阶段只收非BootRoot的System child。
它尚无caller，不把物理lineage等同于PM barrier、可恢复策略或publication/VM证明。

原genuine fixture新增1项，执行同一真实owner的Active/Revoking校验，以及两种真正
mint/bind/activate的异控制实例负控；后者self槽与expected相符，仅captured lineage
不符，覆盖新增join本身。Permit Close、LA撤销及原MM D90后仍保留物理身份，child自身
D90/lease退休后拒绝。完整formal1533/default1166、原ignored5/4、0fail/0filtered；
同源生产RV64 lib check RC0。600项公开输入稳定，4项scope source改变、其他596项相同。

证据与失败历史见[Runtime物理owner校验](evidence/20261017-ordinary-runtime-owner.md)。
World夹具不含真实Runtime ledger Ready组合，不能据此签Runtime恢复/Guest或继承旧成本。
下一项为handoff第2/3项统一scheduler subject及current/return证明；M1保持开放。

### Oct17 接续：动态 System Runtime 与原 terminal scratch

从`a1df2426`接handoff第2–5项最小闭环。统一subject入口沿原BootRoot receipt或普通
System ASOwned/Life/MC身份证明，覆盖scheduler、Yield/Wait双方、fault successor、idle与
current/return；分开实际PM D90 barrier和unavailable位。Active核实际Ready MM，Unhealthy
只授予显式terminal路由。Root专能保持隔离；Dynamic只支持startup/Yield/单线程Exit/fatal。

原terminal enum增加Dynamic MU payload，直接写原scratch，全部可失败检查在切栈前，
原机械尾in-place消费后继或idle。自身Exit不伪造Root plan，不复制16项AbortPlan，不增owner表。
Source coverage仍None并拒真实Reserved。真实FormalRuntimeStorage夹具沿原MM Ready、
五页creator/IPC Move/StartCommit执行current、Permit Close/LA revoke、双subject Yield/Wait
预检、idle wake、Active/Unhealthy/MM D90后的终端和实际PM barrier。

最终formal1539/default1166，0fail/0filtered、原ignored5/4；no-test C4/pinned RV64 check
通过，600项输入同源、8项改变。release lib实际frame/type已测量，未签完整linked机器
SYSTEM/NORMAL53门、Root角色trap、生产PM typed Permit、HS/Guest或typed应用Ready。
原三根policy/issuer/FakeHS是有限Host输入。证据与全部失败见
[动态Runtime接线](evidence/20261017-ordinary-dynamic-runtime.md)。
下一项为handoff第6项inactive动态freeze和第7项原reclaim候选；第8项机器门与M1仍开放。

### Oct17 接续：实际 PM D90 后的 inactive System freeze

从`efc0cbd8`接handoff第6项。原Life Live槽先全表验证再借用，Runtime逐个核原Root
精确StartFact或非Root System MC/lease身份，完成遍历才给首candidate。原PM-dead proof
从Root selector原样提取，共同核真正PM termination，不能把unavailable位当屏障。

原inactive循环在PM D90后逐项复用rootless D90，局部MU直接prepare/revalidate/in-place
commit并发布真实future wakes，无current tuple或用户恢复、不增global scratch/owner表。
MM selector拒Live child，原MC未terminal+ACK的lease继续阻retirement；freeze不等于回收。
原Auth两项Live iterator及真实Runtime多场景覆盖Ready/Waiting、MM Revoking、PM未死拒绝、
真实wake使旧计划拒绝/fresh freeze和原retire WouldBlock。生产/World容量与原roster保留。

精确同源门、实际emitted frame、future临时copy的发现与into修正及有限Host边界见
[inactive动态freeze](evidence/20261017-ordinary-inactive-freeze.md)。下一项为handoff第7项原
动态IPC/Device候选和物理回收尾；第8项完整机器53门、Guest、typed应用Ready及M1仍开放。


### 2026-10-17：handoff 第 7 项动态回收候选的有限接续

原bound退出槽先全表校验，再由Runtime核actual membership/subject：Root仍取原ledger
eligibility/order与canonical termination；System按原AS-owned lease、Frozen/StartFailed/
Detached journal以及retained MC/MM exact incarnation证明物理身份。IPC、Device与原
动态AS driver复用同一借用入口，不新增owner表、BSS、generation字段或回收游标。

真实Runtime在原PM/child/MM D90后执行sticky零Endpoint和pending Invocation的原IPC
receipt、wake预检拒绝无effects及typed Device receipt→原D130；Device硬件成功仅有
受控HS grant输入，Host生产transport仍拒绝。新World owner测试分别在Active/Revoking、
原真实D130/backing Release/ACK/closure/MC退役后核PendingAck；不是同Runtime全物理尾。

审查发现并修复原dynamic尾提前ACK：资源关闭后保留CompletionPendingAck，不能由kernel
绕过普通PM先写DeathJournal的合同。真实PM completion读/日志/exact ACK另列后继，PM
死亡不授予动态进程Root例外。六项新增执行测试、同源五门、失败历史与局部emitted证据见
[动态回收候选](evidence/20261017-ordinary-dynamic-reclaim.md)。第7同Runtime物理全链、
生产Device Stop/PM交付及第8完整机器53门/Guest/F1/F2/M1仍开放。


### 2026-10-17：handoff 第 7 项同 Runtime 物理尾的有限闭环

仅扩展两个原test源。原真实Runtime builder的FnOnce保持原类型，捕获原stable raw
allocation、原五页/key/身份与原两套HS adapter；实际调用才短投影字段，不让mut引用
跨D90/IPC/D130。真实IPC sticky/非空provider及Device三场景沿同一lease的原D130游标、
Output/Private Release/ACK完成五页，含一次HS ACK成功回复丢失后的exact重试；随后实际
原dynamic driver提交PublishedD90 finalizer、原closure记录与MC退役。

真实completion exact replay、无重复物理进度、保持CompletionPendingAck、completion_acknowledged=false及allocator跳槽已执行；
没有代替PM写日志或手工ACK。补齐同一Runtime原owner命名空间机制证据，原生产Boot/
Device transport、真实PM completion read/DeathJournal/typed ACK、完整机器53门/Guest/
F1/F2/M1仍开放。五门与精确有限边界见[同Runtime物理尾](evidence/20261017-ordinary-runtime-reclaim-closure.md)。

### 2026-10-18：PM 空 Receive 使用原 Endpoint Wait

接handoff第7项。审查确认健康PM持续Yield可始终保持Ready，原idle resource driver缺前进机会。
现PM保存Endpoint sequence，空Receive后fresh deadline调用原WaitOne；formal PM分流接原exact
provider叶，沿原source/grant/health/VM/scheduler联合提交，可真正Waiting。序号变化但level0
仍保存新seq，Receive→Wait期间真实入队不会丢wake。Native20、原grant和容量不变。

新增原IPC两交错与M1 PM exact provider正负测试，原PM mock server扩展2×3×3矩阵；
同源formal1550/default1171、PM18/18/11、C4/RV64check和实际Kernel/PM emitted均通过。
分层Host证据不签同一真实PM-current→Wait/VM→idle reclaim整链；active bounded progress、
真实completion权限/read/DeathJournal/ACK、生产transport、完整机器53门/Guest/F1/F2/M1仍开放。
精确输入、失败、成本与缓存清理见[PM Endpoint Wait](evidence/20261018-ordinary-pm-idle-wait.md)。


### Oct18 Root：PM 原 Permit 派生 per-target 观察

先补第7项的授予前置：原PM身份/current/workspace与unique ordinary Prepared Permit，
经过原retained AS/MC事实验证，在PM原表授予不可复制、不可转交的CoordinateReclaim-only
Process观察。原Permit槽保留唯一raw/PM generation，覆盖三态与target physical finalize后
重放；typed Close不查询target arena，已关闭/复用raw不补发。原通用intrinsic拒绝Acquire，
真实正式PM route才带原role/current/health/clock权限。Native21有独立Shared goldens及
原Native ELF/manifest/provenance/canonical machine catalog重建；未放宽旧ABI拒绝门。

该片不接临时PM pending字段，避免Reply/endPending后遗失cap。PM长期custody、完整
CompletionRecord读取/有界DeathJournal/exact ACK、主动ProgressReclaim和完整机器
SYSTEM/NORMAL53门及Guest仍为后继；终态从未acquire、在PM接收前cancel和PM死亡后
custody恢复亦需原合同设计。原World手工ACK只验证机械复用，不完成PM journal。
单C4 feature测试的既有cfg编译缺陷单列ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01，
不得以正式双feature门成功覆盖它。见[有限交付证据](evidence/20261018-ordinary-pm-target-capability.md)。


### Oct18 Root：单 C4 libtest 配置窄修

独立关闭ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01：原测试include补齐被测模块既需的
package-verification条件，保原测试体、18mode和所有容量/feature依赖。689公开输入仅一处
测试cfg变化，完整default332、single-C4 433、dual456均通过，0fail/ignored/filtered；原
默认与双feature名单逐名相同，23项feature差集均按原模块边界核实。无生产/ABI变化，
没有借本片代签Kernel/Guest。actual3工件保留并清本轮owned Cargo缓存。见
[配置修复证据](evidence/20261018-system-services-c4-test-cfg.md)。后继回到handoff第7项
真实PM completion读取、有界DeathJournal/exact ACK与健康代主动ProgressReclaim。

### Oct19接续：initial staging与PM source/escrow合同

Oct16在制表保留为历史。其173 HANDLE-IDENTITY和174 LA-CLOSE现已分别以70ebc687/c2a41ffa完成有限执行验收，具体层次见[AS标识域](evidence/20261019-ordinary-prepared-handle-identity.md)和[LA Close](evidence/20261019-ordinary-prepared-la-close.md)，不关闭其余在制项。

现有Assembler先initial staging再typed Move到PM不能直接组合：成功stage会pin原permit并绑定coordinator，typed Move与ordinary PM owned commit均限fresh/zero-staging；通用StartCommit的source/escrow支持不能代签actual PM lane。后继须在既有2.1/F2 initial-capability与第7 provider159范围定义真实typed source、coordinator/source table/escrow、终局回滚与同gate sticky，不预设一定搬pin、改Kernel或依赖完整Namespace；不松现有guard或伪造grant。这是静态交付缺口，不是已复现生产bug，不新增ID或完成勾选。后继先完成上述source/coordinator/escrow合同及最小原实现，再列同实例真实initial coverage、PM消费、provider IPC/D90 receipt与AS释放门；不把静态projection或Host setup当authority。见[接口组合记录](evidence/20261019-initial-staging-pm-custody-gap.md)。
