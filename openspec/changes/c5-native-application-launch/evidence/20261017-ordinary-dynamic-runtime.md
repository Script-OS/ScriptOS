# 动态 System 的 Runtime 调度与终端接线

2026-10-17，从`a1df2426`接续handoff第2–5项。交付普通System的scheduler/current分流、
最小dispatcher路由及原terminal scratch中的rootless D90。Host实际owner组合与RV64
release lib代码生成已验证；完整Native20机器producer、SYSTEM/NORMAL资源门、硬件/Guest、
typed应用Ready和M1未完成。第6项inactive动态freeze、第7项动态IPC reclaim候选仍开放。

## 原身份与执行策略

共同执行入口先核同一gate的generation、policy、phase和实际PM termination barrier，
再按真实StartFact subject分流。BootRoot仍沿原ledger exact receipt/StartFact校验；
非Root的System沿原ASOwned lease、Life Live事实和MC/MM lineage。prospective Root loss
必须等于原canonical Root plan、已Started且未终止，索引在位移前验证。动态child不增DAG行。

Active恢复还要求原MM Ready、Committed handoff、实际MM Live StartFact与MC Active；
Unhealthy只允许显式terminal-only路由，保留MC Active/Revoking的原MM身份，不要求MM仍Live。
unavailable PM依赖位不等于实际PM死亡。prospective PM loss拒绝用户后继；其他foundation
loss可选择随后进入terminal-only的System。实际PM D90后所有user admission拒绝。
原物理helper本身不授予执行能力，也不依赖Permit observation、当前LA有效性或creator存活。

共同入口覆盖scheduler target、active Yield/Wait source与target、fault-block successor、
idle resume和generic current/return。idle仅复用本次activation已检查的generation scalar，
逐候选重核局部owner/AS/VM，不新增全局health扫描。publication仍持原process/thread/
frame/stack/SATP和真实WaitCore wake，Life仍持原VM switch证明。

dispatcher新增Dynamic与DynamicTerminalOnly。普通路由仅支持原startup寄存器约定、
Yield、单线程1→0的ThreadExit、ProcessExitDeclare与fatal；Unhealthy仅允许退出。
BootReady/ReadyFailed/Install拒绝，BootContext等Cap与Wait不在本最小入口中支持。
Dynamic没有并入`ordinary_current`或Root角色validator；应用typed Ready仍为独立门。
Dynamic同步fault直接D90，本片未接动态demand pager路径。

## 同一个 terminal scratch

原enum改名`PreparedGenerationD90`并增加`Dynamic(MaybeUninit<...>)`。先写合法空MU变体，
再把原字段producer直接输出到最终payload；没有手工tag offset、transmute或16项AbortPlan
副本。读payload的投影均unsafe，要求匹配prepare成功且未消费；实际Dynamic类型单独
断言无Drop。prepare失败直接stop，不读取部分payload、不arm，也不把WRITING当CONSUMING清空。

Dynamic自身退出的prospective Root为None。原Life/Fault/provider/Wait预检、publication
future wakes及successor、revalidate/current/handles、AS/SATP与原硬件gate都在切栈前。
切栈后只消费同一scratch：D90 freeze、publication frozen/wakes、原VM切换、successor或idle。
没有新增owner表、日志或全局scratch。Source coverage传None；真实SourceReserved仍由
原无覆盖门拒绝，不能借MM coverage。inactive的原Root by-value入口仍只处理Root，未冒充第6项。

## 真实 Runtime Host 执行

新增6项：1项ledger策略、1项实际使用的dispatcher leaf、4项真实Runtime组合。
四项组合在稳定`FormalRuntimeStorage`内，用原三根fixture真实提交MM Ready/handoff，
直接借原Life/MC/Resident/Object/Endpoint/Wait/Invocation/Reply和handle table。
沿原retained creator、五页backing、真实AS+metadata IPC Move与owned StartCommit建立child，
并用原Ready MM pager绑定。临时测试Endpoint位于原arena，实际Close客户端后按原owner销毁，
不改MM canonical roster；不移动Life/VM，不另建Endpoint或Invocation命名空间。

三根fixture的policy、issuer、物理传输身份、FakeHS和直接owned commit是明确有限Host输入。
它没有连接F2物理gateway，也未执行生产PM typed Permit IPC或完整机器assembler。
原World容量、已有transfer测试和生产容量均未改变。三处窄reexport仅存在于cfg(test)。
自引用storage在安装内部指针前先由Box<MU<Storage>>转raw；整个fixture只移动raw guard，
从同一raw base投影字段，init成功标记后才允许末尾按完整Storage回收并执行原resident/boot
析构；init未完成时按原MU allocation回收。
不在初始化后返回或解引用Box<Storage>来重新形成覆盖内部raw owner的整体借用。

| 实际场景 | 结果与范围 |
| --- | --- |
| 正常current与Yield | child的scheduler、System current、generic current成功，Root角色current拒绝；真实Permit Close/LA撤销后仍成功。原B1 scan轮转经过PM/MM/creator再回child；两种subject均执行Yield和Wait target的原Life/VM预检，错SATP拒绝。中间Roots只签Life exact current；三根有限fixture不满足完整PM/MM角色trap合同，未放宽产品Root门。 |
| idle wake | 原三个Root逐个沿原WaitCore和publication真正Waiting；child同样deschedule。错generation/thread/SATP拒绝。真实readiness preview/commit唤醒child，原无过滤scan选中它，原VM与publication恢复同一current/frame；只余原三Root注册。硬件由Host回调观察。此机制测试不表示Dynamic dispatcher已支持Wait。 |
| terminal successor/idle | 原creator的Consumed Permit先实际Close，再由原Root D90终止creator。child分别在Active、foundation loss后的Unhealthy、实际MM D90/MC Revoking后进入原Dynamic scratch prepare/revalidate/arm/consume/in-place commit。正常Exit和Kernel Fault均核canonical fact；fault code8拒绝。后继分支实际恢复Root，idle分支的其他Root已真实Waiting。child退出后不再可选。 |
| 实际PM barrier | child保持真实Ready/Live，foundation Root D90后其terminal恢复策略仍允许；原inactive idle入口实际PM D90后，scheduler返回ProcessExiting。原physical helper仍能证明该Live child。这不是inactive child freeze完成，第6项仍须实现。 |
| 能力隔离与ledger负控 | 两种路由的实际leaf拒绝Root专能/Cap/Wait，保留坏decode状态与terminal ProcessExiting；原ledger测试拒绝错generation和错误prospective index/process/generation，核不可用PM位与实际PM D90的区别。 |

Host不执行CSR、汇编切栈或Guest。terminal测试执行原scratch状态机、owner预检与机械尾，
hardware SATP仅由回调观察，不能据此签硬件恢复、真实13根机器或Guest。

## 最终同源门与 emitted 局部证据

本机根`target/evidence/m1-20261017/ordinary-dynamic-runtime-v1/`；不提交target工件。
`before.json`保留600项公开输入及原scope，扩围三处test-only export在写前记录于
`scope-extension-v1.json`。最终8项源改变、592项与`a1df2426`相同，运行前后稳定。
`source-final-v4.json` SHA256 `ecd863dd36aea44ac0e5d8773158dc35260f467d5458236c089154ad36259106`；
完整8源patch 124891 B，SHA256 `9e355f575ebfef2e35c7a403b2e8dcf68a17eb78af24c375f4092b895f775026`。

| 门 | 实际结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v16` | formal1539pass/0fail/5原ignored/0filtered；35.93秒，actual binary fresh=false | `a5ba667dff67ea5a0e8842151299e5dde5a0f06f3b19b55135070d946bea0b3d` |
| `host-default-v2` | default1166pass/0fail/4原ignored/0filtered；21.81秒，actual binary fresh=false | `b58b778d5099c4a1f53863138e9a8b0f95e121fec5ea4905abd9427e5a19ffbb` |
| `host-c4-v2` | 无test C4 lib check RC0，7.8秒，无harness | `b4ab4519032912d6a08ba7657a65746c2286e79f26f29e0817dd6138ba4745ef` |
| `rv64-check-v6` | pinned nightly/formal-m1生产lib check RC0，11.28秒，无harness | `6711908f7cf21760af1f853a6d657b767f442fbc5ac4cfe65f5910a67917dbc1` |
| `rv64-codegen-v4` | pinned nightly release/formal-m1 lib实际ASM/LLVM代码生成RC0；38.21秒 | `84aae73723d2d4f558b329176219b45446de2177d2fd8016c4d7c7b1b89f4cea` |

formal实际测试程序68424608 B，SHA256
`b45364c13c1e447aa9dae9de479363e87728fe1ed27276ab66f1cc2eb68707d5`；
request SHA256 `13347b03f1e399d62294b0d05958126713f42063aee76549524f2bc2fc2b978a`。
Host沿原stable、offline/locked、32 MiB stack、jobs2、incremental0/test debug0，完整roster。
RV64沿原nightly-2026-07-20、自定义target与build-std，不改ABI/profile/栈预算。

release lib通过`-Zemit-stack-sizes -Zprint-type-sizes --emit=asm,llvm-ir`产生2583项真实
stack size记录。ASM 17285005 B，SHA256
`7347bbfc670bc656b074b388cbd1f46207e1fb80971aa8f67caaf25bf493c0ae`。
Dynamic handler自身224 B、rootless producer608 B、原Life字段producer8912 B、共享finish416 B、
post-switch tail352 B；这些是各函数frame，不能相加冒充全路径预算。handler、rootless producer、
finish与tail中无memcpy/memset调用；原Life字段producer仍有原字段copy，不能声称全路径无copy。
实际Dynamic类型18704 B、原MM类型和新enum均20336 B、原scratch25584 B/align16、
FormalRuntimeStorage30896128 B/align4096。新variant未超过原MM容量。

`emitted-local-report.json`与三个实际函数ASM摘录保留局部测量。没有linked机器ELF、
SYSTEM/NORMAL当前profiles、完整调用图/bootstrap/runtime/BSS/restore-prefix53门；不继承旧N
候选成本。Native20全producer与这些机器门、strict/ordinary Guest仍由handoff第8项验收。

v2首轮门后，两Cargo cache经lsof两次确认无打开文件，先核18份工件摘要，保留103份
dep-info、fingerprint、实际kernel metadata及全部程序/日志/ASM/LLVM，再清理两owned cache，
原allocated706072576 B。独立review修正后v4重跑，最终再次核26份实际工件并保留103份
dep-info等证据，清理`target/m1-f2-host`与`target/m1-f2-kernel`，本轮原allocated706560000 B。
收据分别为`cache-cleanup-v1/receipt.json`与`cache-cleanup-v2/receipt.json`；这些不是扣除
证据副本后的净释放量，也不是同一时刻的重复缓存。未触碰其他项目缓存。

## 失败历史

- Host-v1/RV64-check-v1：ThreadKey私有导入及新增route穷尽分支编译失败，保留RC101。
- Host-v2：1532pass/1fail；RootReady leaf结构测试发现Dynamic分支内回复，改为外层拒绝。
  v4新增combined Dynamic invariant arm使stop数3→4；保留全部原角色/leaf断言并显式核新增arm。
- Host-v3：测试install-key source类型错误；v4另遇Noop没有绑定实际Wait ThreadKey，均修正。
  v5完整1535pass早于真实Runtime builder，不作为最终组合验收。
- Host-v6/v7：新增Host pure方法cfg、测试TableRef引用编译失败；v7误改原fixture的引用行已还原。
- Host-v8：1535pass/1fail；三根fixture没有连接F2 workspace gateway。改用原明确有限物理
  transport输入，没有放宽生产workspace门；v9完整1536pass仅为当时smoke证据。
- Host-v10：新测试调用名/unsafe范围编译失败。v11实际1535pass/3fail：hart尚未adopt、
  creator仍持Consumed Permit时原零child closure拒绝；修正原操作顺序，先adopt及真实Close。
- Host-v12：1537pass/1fail；三根fixture不能签完整Root role current。保留System回程generic
  oracle，Root中段只核原Life exact tuple；产品Root validator不变。
- Host-v13：1538pass/1fail；inactive PM入口正确拒绝仍有Running child。最终PM测试让child
  保持Ready并沿真正idle入口，不伪造terminal-only Wait。v14当时完整1539pass，后续独立review仍发现下项unsafe问题。
- v14完整1539pass后，独立review发现新fixture在自引用初始化后移动/解引用Box的unsafe
  别名合同问题。该通过保留为历史；修复为初始化前into_raw、仅raw投影、末尾guard回收，
  四项Runtime测试一起修正。没有放宽产品或Root gate；修后重新冻结并重跑全部最终门。
- v15：1535pass/4fail；修复raw guard时额外增加的Storage无Drop断言不成立，原resident/boot
  确有析构。改成init成功标记，最后按完整Storage执行原Drop，不丢失析构；初始化失败路径
  则按原MU allocation释放。该失败没有建立任何新child，产品门未变。
- RV64-check-v2/v3/v4及codegen-v1/v2/v3均为历史版本。

下一项是[handoff](../handoff-20261017.md#接手顺序与架构控制点)第6项：实际PM D90后由
inactive kernel沿原Life Live槽逐项freeze动态child，再接第7项原reclaim候选；不得另建owner列表。
