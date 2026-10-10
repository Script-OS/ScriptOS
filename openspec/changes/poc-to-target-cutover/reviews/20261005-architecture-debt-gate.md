# 架构债务门与当前合同修复复核（2026-10-05）

按P0-C、C6/C7删除/覆盖映射、正式verifier和两个已提交修复逐项核对24个接点。确认两个独立P2：债务门吞掉扫描错误，可以在12类都没有成功扫描时宣称全部归零；分类又把宿主child PID与否定legacy的说明计为guest架构债务。分别提出[错误传播](../../architecture-debt-scan-error-propagation/proposal.md)与[观测范围对账](../../architecture-debt-observation-scope/proposal.md)，各4项未实施。真实工作树仍因847/819、626/610超限返回1，结果不与错误对照混同，不提高baseline、不通过改名或删注释消除计数。

| ID | Task/spec接点 | 证据与审计结论 |
|---|---|---|
| G01 | P0-C；monotonic baseline | architecture-debt-baseline.tsv从4315d58e登记12类最大值，文字明确只可下调。当前baseline与原提交字节相同；819/610不是本轮推算的新上限。 |
| G02 | P0-C；扫描范围 | 实际scope为crates；只查rs/S/sh/toml，排除boot target、checker自身、verify脚本和_retry脚本。架构正文和OpenSpec不参与计数；本轮两个文档提交没有改变真实847/626。 |
| G03 | P0-C；12类规则 | 同一check_debt核legacy syscall、PID/Message、ProcessContext、2MiB、raw console、VERIFY/NORMAL、SRST、loader、raw device、cross-process uaccess、embedded scenario、raw HPA/GPA。原pattern未变，不把新增机制实体或测试框架塞入观察门。 |
| G04 | P0-C/C6；计数意义 | 单位是匹配的物理源码行，一个行内多个词仍计1；注释、字符串与测试源码也可能计数。它是既有文本门，不自证某条命中是生产可达架构债务，也不能代替C6 exact删除/替代验证。 |
| G05 | P0-C；执行前置 | unknown参数、不可发现rg、缺baseline有显式非零路径；default缺category时baseline_for失败也拒绝。command可发现只证明存在，不证明本次读取成功；这些前置不能替代扫描状态处理。 |
| G06 | P0-C；default提交 | 完整扫描后current大于limit设置FAIL并最终RC1；0为CLEARED、其余为DEBT。真实扫描当前11类非零、一类ProcessContext=0；不以部分源码或旧摘要签署整仓库无债务。 |
| G07 | C7；expect-zero | 该模式把每类limit固定为0，不使用baseline放行非零。源码仍共享同一扫描/计数错误路径，所以更严格的阈值并不能拒绝“根本没有扫描成功”。 |
| G08 | C6；details | details只打印非零类收集到的命中位置；不会独立重扫、判断工具状态或证明未显示的文件可读。保留234663-byte真实details及其实际RC1，路径/行文字与后续库存共同引用。 |
| G09 | P0-C；确认P2 | check_debt把rg stderr丢到/dev/null，再用`|| true`丢掉状态。空stdout进入count=0后标CLEARED；外层set-e无法恢复已经吞掉的错误。修复属于观测门错误传播，不改变任何OS权限或运行时。 |
| G10 | P0-C/C7；错误对照 | 冻结原脚本的default/expect-zero中，每类shim实际返回2；两个原对照及两次诊断保全复跑均RC0、12个CLEARED。expect-zero打印architecture debt is zero。独立trace保存各12条原argv与错误原因，script stderr为空来自原重定向。 |
| G11 | P0-C；无匹配控制 | 同一shim返回1/空stdout时default RC0且12类CLEARED，和全错误default的stdout完全同SHA。这确认当前实现确实无法区分正常无匹配与扫描失败；本项修复必须保留正常无匹配语义。 |
| G12 | P0-C/C7；有匹配控制 | 仅ProcessContext返回一个匹配、其余正常无匹配；default和expect-zero均报告current1/limit0、REGRESSION并RC1。计数/阈值路径确实工作，缺陷位于扫描错误传播，不是所有情况下都假成功。 |
| G13 | 操作错误；真实rg边界 | 在专属不可读rs fixture上，真实rg返回2、空stdout和Permission denied(os error13)。恢复权限后删除该fixture。这只证明真实读取错误的状态与shim对应，未声称主仓库当时有不可读文件，也没有执行修后的门。 |
| G14 | 当前正式前置；实际拒绝 | Root在7d2a80cc执行default、在18f27e7c执行details，两次真实RC1。PID/Message847/819和raw HPA/GPA626/610均REGRESSION；其余类别在原阈值内。该拒绝不因错误处理立项或文档同步而消失，不能把P2修复当成正式门变绿。 |
| G15 | P0-C；历史/current输入 | 当前453份eligible源20096478 bytes，初始4315d58e为156份2392140 bytes；各按原checker跑default/details，当前RC1/1、历史RC0/0，当前12类与两份真实live收据完全相等。PID/Message原812→847，增64/减29、净35，baseline原819提供7行余量；raw地址610→626，增52/减36、净16。path+完整行文字multiset排除行号移动假增量，源不作ELF/guest证明。 |
| G16 | P0-C/C6；确认分类P2 | PID净增35中run.sh宿主child PID净增25，正式PM/lib两条“不继承legacy PID/Message”说明也被计数；raw HPA/GPA还命中现代HiveBase coherent mapping及kernel已验证历史fact注释，原C7明确保留合法私有地址管理。这些命中与类别声称的guest路由/裸地址authority不符，另立范围对账。其他新增/移除行仍逐条审阅，不因这些反例自动免除实际legacy或抬高baseline。 |
| G17 | 正式verifier；门的调用边 | verify-formal-abi.sh带set-eu，在host/cross/ELF/depth等段之后直接调用checker，成功后才输出enforced gates passed并进入原签名raw段。checker的非零可阻止继续，错误对照RC0则无法传递“扫描未完成”；本轮未实际执行整条verifier或签名链。 |
| G18 | 当前profile/guest；独立前置 | [整代profile同步项目](../../formal-profile-artifact-reconciliation/tasks.md)原5项仍未勾，精确比较、新盘/同盘重启沿原项目。2ecd60b6隔离生成profile后的原gate债务RC1和设备trace不是本工作树全门通过；没有由本轮签署十一根Ready、SRST或C5登录/shell/app-deps。 |
| A01 | anonymous 1.1；当前授权 | 7d2a80cc原3/3：C4 roster先复制bulk-only新根，再只给Package/assembler赋Reserve/Commit/Decommit/Release。formal op7重验Active MemoryControl/ledger，仍限制本代BootRoot；Committed Preserve range先物化resident再返回Success。HS stopped workspace/Frozen owner边界仍为私有机制，未由文档授普通进程匿名能力。 |
| A02 | anonymous 1.2；历史/当前合同 | memory-service仅empty-page-purge结语更新：§253 dated关闭门是历史checkpoint，当前限定接线与原C4出口独立引用；普通进程、完整empty/drain、terminal ACK、H4、all-hart/aperture/backing仍保留验证门。没有把host journal/codec替代跨层运行。 |
| A03 | anonymous 1.3；限定提交 | 7d2a80cc四路径均文档，其他M1 hunk不混入；16个本地链接在该提交可解析。原C4与原host审计为既有收据，Root只静态核源码/提交和重新strict，无新Rust、ELF或guest。 |
| E01 | Block effect 1.1；状态与阶段 | 18f27e7c原3/3：withdraw_staged只接受Staged，mark_dispatched先于发布；原driver完成后仍有后置revalidation失败改写Unavailable的分支。Buffer Published binding只读且terminal-revoked拒绝，Reply过期按deadline仲裁；这些静态事实不足以证明效果不明Unavailable已能到达有效RawStore调用，B20可达性保持待证。 |
| E02 | Block effect 1.2；恢复合同 | Device §6.1与RawStore §6明确：零效果需要未发布且撤回的Write/provider保证，Unavailable数值或未见Success不能自证；已Dispatched Write沿效果未知/failstop，Read caller copy独立，Flush非Success不授恢复。consumer首笔无已知Success时的分类仍未改，此文档同步不是运行分支修复。 |
| E03 | Block effect 1.3；证据边界 | 18f27e7c五路径仅合同及本change文档，27个本地链接在该提交解析。原RE05七项fixture首笔零I/O Unavailable注入只证明consumer分类，未运行真实custody/IPC/device；Root无新增运行测试、不新增可达缺陷结论。 |

七次shim执行、一次真实rg权限错误、两次Root真实worktree门、四次冻结源码门与两个修复提交字节见[证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/architecture-debt-gate-20261005/index.md)。两次早期错误对照没有把诊断写入trace，之后两次只补诊断保全；原日志全部保留，不把复跑计成新条件。两个修复各保持PROPOSED、4项未勾；两项文档原6/6仅按其限定范围接受。

本轮没有产品实现、baseline/pattern/scope修改、Cargo/QEMU/签名运行或原cutover任务勾选。两个P2独立立项，实际legacy来源与长期退役不混入限定观测修复。整体OS审计继续。

磁盘维护另记：确认ScriptOS没有活跃编译/QEMU后，仅清理c4-exit-cargo及scriptos-rv64内24个deps/build/incremental/.fingerprint缓存目录，文件逻辑总计4312106758 bytes（约4.0GiB）。28份目录顶部/非缓存最终ELF清理前后SHA相同；完整c4-audit目录、raw、冻结输入和签名材料保留，既有post-repair归档SHA核通过。最初全局进程检查因另一仓库的cargo暂停清理，核其cwd/打开文件不属ScriptOS后才按本仓库范围检查；没有终止任何进程。清理后即时可用24GiB，不把整个卷余量变化都归因于本次清理。
