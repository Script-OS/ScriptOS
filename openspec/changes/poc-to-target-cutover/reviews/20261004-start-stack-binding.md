# 初始栈绑定修正逐项复审（2026-10-04）

冻结基线 `b011e240ff3168112d2a457a5bfbb15e38444af3`。按 [start-stack-binding-integrity](../../start-stack-binding-integrity/proposal.md) 的5项 task及原设计，复核工作树中的共享 initial execution gate、ordinary/BootWired 控制和失败回滚。**当前修正已补齐原 P2 的 Stack selector 与 pager/population 检查；123项唯一原 host tests、RV64 library check、正式 kernel-only ELF build及两条 strict 通过。本轮未确认新缺陷。修正尚未提交，原 tasks 仍5项未勾选，不能据本审计宣称原 change 或整机验收完成。**本聊天只交付审计证据与导航，没有修改产品实现或原 proposal/design/tasks。

## 输入及实际执行

执行前冻结331项：320项源码/构建输入来自 sos-kernel 的12个本地 path crate及 Cargo 输入，11项合同/前轮报告。唯一与 HEAD 不同的源码是 `lifecycle.rs`，工作字节 SHA256 为 `8113585e9121c1778bd1309115929c217e6ee08cdb4f237a40ac6e8c6a6fa619`，HEAD blob为 `d04073cd0301057954b7d06a5b4733f397a158304c66dfc24a7614ab7d19e400`，完整 working patch已保全。D113、D125有其他聊天的既有文档编辑，冻结的是实际工作字节。此集合是选定 Cargo path manifest closure，不是完整 macro/generated/compiler/registry 源码闭包证明。

使用 explicit rustup stable rustc/rustdoc、C4 feature、Apple host target和独占 Cargo target构建一次原 libtest executable，再按其实际 `--help` 支持的多 filter/`--exact` 执行16项栈/pager/启动控制。随后执行整个 `boot_generation::tests::` 的104项，另补3项原 publication/BootWired 控制，**123个唯一名、123次执行、0失败**；没有把 filtered out或历史测试相加为本轮覆盖。原测试使用 NoopPublication、FakePublication、FakeObjects、FixtureBootResidentGateway及真实 host VM/PTE机制，不是 production static slots、真实 hart调度或VU首次执行。

RV64 `--lib` check通过。为了检查修改进入正式 kernel artifact，后采集3项 machine profile/custom target/原构建脚本输入，按冻结 `verify-formal-abi.sh` 中的 kernel-only recipe，以 `nightly-2026-07-20` 重建 PIC core和正式 `sos-kernel-formal-c3`，保留原构建日志、ELF header及工件SHA。此前命令每次前后核331项，补充后的 formal命令核334项，均无漂移。这个成功 ELF build不等于执行完整 verify-formal-abi门、签名链、boot bundle生成或QEMU。

共13条成功命令：stable rustc/cargo版本、host libtest构建/help、两组原tests、RV64 library check、两条strict、3项补充控制、formal rustc版本、formal kernel构建、ELF headers。`RUST_MIN_STACK=33554432`只配置宿主测试线程，不改变guest stack或填补M1资源矩阵。未执行signing、QEMU、登录、shell或普通`/app`/`/deps`。

## 按 task/spec 逐项核对

权威为原change设计、[启动架构](../../../../docs/architecture/execution/startup-and-exit.md)和 [Native ABI10继承的v9.1 §4.3](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)。表中 lifecycle行号取冻结物理字节；Atlas scoped calls仅定位，返回2个caller但明确focus budget gap，不据它证明全仓无其他consumer。

| ID | task/spec及接缝 | 实现与证据判断 |
|---|---|---|
| SB01 | task1.1；exact Stack selector | lifecycle:24559–24584在原 `layout_record(plan.stack)` 上检查 `binding.kind == Stack`；不接受仅权限恰为RW+NX的Anonymous数据。没有新增角色表或第二份stack truth。 |
| SB02 | task1.1/1.2；普通ServicePager population | 同一 gate只接受DownwardStack；普通full commitment用 `committed_size=stack.size` 表达，新增正控制实际成功Live，不保留FullyMapped fallback。 |
| SB03 | task1.1/1.2；BootWired population | 同一gate只接受FullyMapped。fixture_boot_layout:25693重算digest并设置BootWired；独立BootRoot控制经过draft、final preflight、commit和ledger StartFact核对成功。104项generation也通过，不能由此声称guest已启动。 |
| SB04 | task1.1/1.2；永久双guard | 所选Stack两侧各至少一页；原guard_ranges:23332继续要求页对齐、checked加减与同canonical half；原building校验保护span不重叠。原guard不可映射/record重叠test在本轮通过。 |
| SB05 | task1.1；合法Anonymous/TLS角色 | 新错误selector案例保留原TLS Anonymous/FullyMapped数据record，mint/seal仍成功，仅当它被选为初始stack时commit拒绝。普通正控制仍使用同一TLS，合法数据没有被全局禁用。 |
| SB06 | task1.1/1.2；ordinary与boot共用final gate | `validate_layout_for_commit`:24470只取DraftBound layout/root后调用snapshot核心；ordinary preflight:15500附近与boot preflight:14219附近都经此路。boot draft:5510还早期调用同一核心，未新增第二套解释。 |
| SB07 | task1.2；既有对象/owner约束 | building `validate_new_mapping_record`:23193调用binding、population与guard规则；Anonymous/Stack要求Private、对象/charge workspace身份受核。此次只补selected-role门，不重铸MemoryObject、ownership、security或计费身份。 |
| SB08 | task1.2；seal/generation及真实PTE | snapshot:24496先核launch/seal generation/digest/pager，再核supervisor branch、StartupData、mapping generation和原record↔PTE全量一致性。不是仅凭descriptor自报Stack或fixture重算digest放行。pager drift/seal拒绝原tests通过。 |
| SB09 | task1.2/1.3；initial SP | checked base+offset后必须处于initial_mapped_range且16对齐；DownwardStack允许的区间为非空InitialCommittedRange。原SP低于frontier和misalignment控制拒绝；reserved-but-uncommitted不是合法初始SP。 |
| SB10 | task1.2；guard/uncommitted/W^X/PTE持续约束 | `verify_layout_pte_consistency`:24286覆盖initial population、空guard和多余leaf；后续SP页RW+NX、guard逐页unmapped及全AS W^X检查保留。building错误与final terminal-abort是不同测试相位，不能互相替代。 |
| SB11 | task1.3；两个历史错误现状转为拒绝 | 新 `initial_stack_selector_requires_typed_binding_and_pager_population`:32048覆盖原Anonymous TLS selector和ServicePager typed Stack/FullyMapped两case；二者有合法seal和host PTE，Prepare后commit返回OperationDenied、Process StartFailed、无StartFact。没有把旧“错误接受”观察合入作成功回归。 |
| SB12 | task1.3；Move/Delegate、coordinator、预算 | 同一两case先成功stage Move和Delegate，随后断言source重新可解析、retains==releases、pending0、pinfalse、staged budget2→0、Thread保持Created。`authority_usage`第一分量是drafts_remaining，(1,2)→(1,0)不是“所有容量清零”。 |
| SB13 | task1.3；publication reservation与StartFailed寿命 | 新case使用NoopPublication，未直接观测production token。源码terminal_abort:20268→abort→commit_prepared_abort_state:15903调用两侧release_launch_slots；另运行FakePublication拒绝原test，观察release_calls1。proc:1430只撤exact reservation，真实Process/Thread仍留到D90 finalize，不能要求失败立刻复用槽。 |
| SB14 | task1.3；首个publication effect前失效 | ordinary布局失败沿原terminal abort，先回滚再返回状态；boot preflight保持effect-free，由外层generation composite统一选择failure。新校验位于原只读snapshot，未在ProcessLive/ThreadReady发布尾段加入可失败步骤。 |
| SB15 | task1.3；合法部分/全部普通commit与重放 | 原normal start fixture保留单页commit的DownwardStack；正常发布与原duplicate commit通过。新增全部commit普通栈通过，BootWired完整栈控制也通过。Consumed重放返回原StartFact，不重新启动。 |
| SB16 | task1.4；适用启动/VM/pager回归 | 16项定向tests包含Stack growth/D90邻接、malformed/premapped、pager binding drift、Prepare容量失败等，104项generation模块检查共同boot路径；3补充项明确FakePublication和BootRoot控制。只覆盖实际123个原host测试，不等于全kernel/all-hart闭包。 |
| SB17 | task1.4；正式构建与runtime边界 | stable RV64 library及nightly custom-target kernel-only ET_DYN构建成功。原正式ABI、签名、全root bundle/boot、QEMU尚未本轮运行；C4原受限出口、M1准入/普通User producer和登录/app依赖机制各自保持原证据等级。 |
| SB18 | task1.5；strict/引用/diff与唯一进度 | stack原change和umbrella strict均RC0；报告引用及audit-only diff检查另记录。原5tasks仍unchecked，本轮不代勾、改写原设计或phase；审计导航只写“未提交修正已复验”，不标已实施关闭。 |
| SB19 | task1.4/1.5；输入、归档与磁盘 | 完整冻结ZIP、source patch、真实stdout/stderr、123名census、工具链与工件SHA、Luna字面清单均保全；独占Cargo缓存仅在归档并核验后清理，其他聊天target不动。整体OS审计继续。 |

原 [LIFE-1审计](20261003-start-transaction.md)的48项baseline/两项错误观察是历史证据，未计入123项。request deadline等号、MappingSet文档副本和current-evidence文档债务仍沿各自原change，不把它们混入此次栈修正。Boot本地布局通过也不消除 [旧kernel/service HPA冲突](../../legacy-boot-image-hpa-overlap/proposal.md)，更不填补正式M1运行闭包。

## 交付及限制

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-stack-binding-20261004/manifest.json)记录全部输入/实际命令、独立字面清单、scope、publication和清理收据。Luna原inventory的assertion formatter曾把字符用空格连接，已按冻结Rust物理slice修正55条，源SHA不变；它只承担清单，不执行tests或替代审计判断。定位过程中不存在文件/路径猜测与截断读取另记在notes，它们不是OS测试失败。

本轮没有新确认finding或新OpenSpec实体，没有产品源码改动。可以确认的是这组冻结修正的限定静态合同与host回归；原owner提交、原任务回填和所需完整正式门完成后，才能更新change关闭状态。运行后是否可登录、进入shell、执行含`/app`和`/deps`的普通应用，仍需M1原实施链在同一正式guest中验收。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/start-stack-binding-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/start-stack-binding-20261004/verify.py --current
```

verifier只核证据/当前漂移，不编译或运行guest。
