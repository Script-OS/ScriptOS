# assembler Ready 前 preparation 逐项审计（2026-10-04）

承接[Package/catalog P21](20261003-package-catalog.md)与[namespace N25](20261003-namespace-identity.md)，按 task5.5、ASM-1、BootstrapPreparationRecord 和实际 Entry 核对15项。当前确认一处 **P2 文档状态冲突**，追加既有[phase 当前证据同步项目](../../phase-current-evidence-reconciliation/proposal.md)的一段修正范围，仍 PROPOSED/未实施；没有确认新增产品实现缺陷。39项原host测试通过，不等于普通应用激活。

## Task/spec 与实际消费者

| 编号 | task/spec | 当前实现与证据限制 |
|---|---|---|
| AR01 | task5.5、ASM-1 与普通 Assembly 分层 | `bin/assembler.rs` 实际走 selector→own context/role→三窗→MM NativeHeap→prepare→scratch释放→Ready→Sleep。prepare只保存无用户catalog输入，不创建 User/AssemblyRevision/NamespaceHandle，不处理普通Action Start。旧task5.5/原C4出口不重开，不代签C5 /app、/deps。 |
| AR02 | 独立 selector 与窗口前置 | `assembler_runtime` 核 BootRoot EntryContract/argv0/NoEnvironment 和 assembler typed provisioning；acquire预检页对齐、非零、三窗不重叠，exact MM回复和不同Buffer。当前轮静态核对实际Entry调用；未运行runtime三项旧tests或MM/trap/guest，不以 unsafe helper的null/alignment门替代其完整caller前置。 |
| AR03 | Identity观察先于recover/任何持久化 | `prepare_with` 先 DescribeRecovery 并绑定独立store，返回owned header后才raw调用；没有ResolveCreation、User写入或LaunchAuthority动作。原prepare test验证Unavailable停止并保留destination，正向/旧Head复用脚本计LaunchAuthority0；这不是原kernel权威授予的执行证据。 |
| AR04 | 完整恢复与absence | `assembler_preparation::recover` 先核store、anchor与Head id/sequence；空Head不读取对象，完整record需128..154660长度、exactcopied、全文raw ID与store。孤立对象、缺页/损坏/source失败不能当空库。10项原core tests通过；旧catalog结构合法可返回，由上层重查当前selector。 |
| AR05 | raw分页与私有目的地 | `recover_with` 从认证session/Head取原事实，`read_object` 按4096窗口装配caller-owned缓冲，total跨页固定、非零copied与端点受限；完整检查再parse。原raw分页/短读/source负例通过；没有owner页Rust reference跨invocation，不把脚本页当实际MM映射。 |
| AR06 | receipt与正文分别绑定selector | prepare恢复后仍调用DescribeCatalog/Range；两者各核independent binding，全文canonical+raw ID+commitment重算，再对action/node counts及forest顺序exact revisions逐项比较。原prepare四种Unavailable/坏binding/错revision/额外node拒绝，未到persist。它不是只拿receipt授权普通执行。 |
| AR07 | 同一destination与无新增cache | full MAX_BYTES可承载旧Head大于当前catalog；Range写header后的caller-owned区，encode_in_place在写header前核原catalog与binding，header128/normal_workspace_count1。物理shared codec本轮静态；成功Entry临时heap控制区/业务切片分开，无156KiB BSS或新的PreparationId。 |
| AR08 | 恢复的exact Head不被后来观察替换 | persist先重读session/Head，与原recover的ID/sequence或verifiedabsence完全相等才复用/写；同ID不同sequence同样拒绝，不把新Head改作CAS基线。原prepare newly-present与raw变化矩阵通过；catalog匹配不能跳过当前Identity/Package查询。 |
| AR09 | 同record复用与ObjectPut→CAS | 同Head已命名该有效record时返回原sequence、不重复put/CAS；其它Head先逐页Begin/Write/Commit，再从原ID/sequence做RefCAS，absent为(0,0)。原正向、复用、replacement、大record、conflict tests通过；孤立put不成为preparation事实。 |
| AR10 | operation号与Deduplicated排除误报 | operation取session.anchor+1，Commit后取返回anchor+1作CAS号。实际raw-store existing-claim路径仍构造原receipt COW/generation plan；shared terminal结果对New/Deduplicated都返回proposed anchor，不是“dedup无提交而重用PUT号”。这些provider路径本轮静态，不声称adapter脚本或三项COW测试执行了dedup Native入口。 |
| AR11 | unknown effect停止新业务 | Begin/Write/Commit/CAS的transport、snapshot Close、TakeResult、Invocation Close/协议/progress异常只收尾原invocation；Wait timeout cancel一次，late success不准新Abort/Commit/CAS。原raw fault scripts通过；无descriptor的Commit/CAS不假造SnapshotClose case，mutation target×fault循环的被跳过组合不算已覆盖。 |
| AR12 | known provider拒绝才Abort | 仅canonical WriteObjectChunk拒绝、原terminal与close成功才一次Abort；Abort失败继续向上传递。wrong total/progress和非canonical reply直接停止，不调用Abort。原write-rejection/unknown-abort/progress/transport负例通过；不宣称所有provider拒绝都会自动清理或该函数完成D90。 |
| AR13 | 原raw COW crash前缀闭包 | 三项原 `bootstrap_preparation_durable` 运行原formatter/mount/COW；17个Write/Flush events的0..17前缀×pending false/true=36次，经原RecoverOpen后只接受旧Head33次或新Head3次exact id/sequence，最终claim bytes为新完整record。孤立put无Head，诚实raw hash下坏commitment仍拒绝。36是快照观察，不是36tests/Native故障/物理掉电。 |
| AR14 | heap释放与Ready/失败接线 | Entry的prepare_inputs返回value facts并结束payloadborrow；成功后dealloc/decommit/finish/release/finish/is_released后Ready，错误走Stage/ReadyFailed/原ProcessExit，不继续scrub未知transferred窗。本轮仅静态接线，沿既有heap/C4出口证据，未新跑heap、RV64或D90/D130。 |
| AR15 | 当前状态与历史出口 | **[P2]** BootstrapPreparationRecord当前验收末段仍写同盘重启/同链故障矩阵未闭合、C4exit未达；原 `c4-runtime-acceptance-evidence/post-repair-acceptance.md` 已保存两次实际consumer、五份mount对照、Head22同盘幂等和十一根故障闭包，umbrella开头/phase同源。仅拟改该一段，沿既有phase项目追加，不新增状态authority；原出口、当前host及未实现用户激活分别陈述。 |

## 原执行、冻结与限制

baseline `abd377aea7d2d3c304c11f6f3b6fc61b56a2ca84`；317份完整输入=300份源码/构建/fixture/machine+17份spec、原task/报告/出口和既有项目。10个Cargo path crates，300源码输入全部与baselineHEAD相同。两次original no-run host构建的53份实际depfiles列出164条本地路径，全部在freeze内；保守include/macro资产不证明所有target已运行，不包含compiler/registry/environment完整闭包。

原system-services lib的prepare6、preparation10、raw20，共36项；原packaging durable target3，共39个唯一passed，0failed/ignored。显式stable RUSTC/RUSTDOC 1.98.1、locked/offline/aarch64-apple-darwin，专属Cargo目录、无增量/debug、清继承Rust flags。两个测试binary和原compiler JSON保全。辅助hostproducer若仅编译，不算执行或生成镜像。

版本2、构建2、原test groups4、OpenSpec strict2，共10条真实命令。前八条所有317输入均无漂移；最后两条strict消费已记录的本轮phase项目三文件扩展，原源码/其它spec/task仍无漂移。初始审计driver因为durable test多行println漏识别一个成功名称而RC1；八个product commands全部RC0、durable原summary3passed。随后只重新解析原日志，补全39项census，没有重跑产品测试，错误/修正保留。

[证据目录](https://github.com/Script-OS/ScriptOS/tree/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-prepare-20261004)含完整冻结输入、原命令/日志、testcensus/两binary、actualdepfiles、物理witness、Luna只读盘点/hash对齐、proposal扩展前后hash、专属缓存清理及publication/manifest/verifier。`--current`区分原源码/spec漂移、Root本轮proposal三文件和两处精确导航，禁止把其他agent WIP并入审计提交。

本轮仅审计与扩展既有OpenSpec提案；不直接修正格式文档、不改产品或原task/设计/架构。未执行签名、生成密钥或启动镜像，也未执行QEMU/RV64/登录/shell/用户assembly/actualdeps运行。长期OS审计继续，确认的文档修正保持原项目未实施状态。
