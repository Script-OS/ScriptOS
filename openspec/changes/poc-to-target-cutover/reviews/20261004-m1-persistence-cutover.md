# M1 持久化、关机、资源验收与生产切换审计（2026-10-04）

本轮按 H1–H4、I1–I3、J1–J3、K1–K3 的 task/spec 核对13个实施切片，接续 [A–G主链的33项报告](20261004-m1-login-app-chain.md)，共同覆盖当前M1交接的46片。确认一项独立P2：旧NORMAL验证工具用全局进程名清理/timeout，会把其他验证或交互会话纳入终止目标；已先立 [进程归属项目](../../legacy-normal-harness-process-ownership/proposal.md)，5项任务均未实施，原脚本未改。

四个change的tasks各勾选3项**设计交接**，implementation-plan均明确 `runtime NOT IMPLEMENTED`。本轮不把这些勾选、旧文件树分支命令、guest SRST、host codec或C4根启动算作M1运行成果。fork/rollback、多owner关机、D121矩阵和唯一默认生产入口仍由原change交付；没有为已规划缺口重复立项。

## 输入和事实边界

冻结HEAD为 `17cffd6a1f7842ed2e8092ea9ae0bf83616ede15`。162个物理输入包含47个源码/清单和115个文档，47个源码输入全部与该HEAD相同。65个未跟踪输入中4个为本轮新提案，其余61个属于已有设计交接；24个受跟踪文档仍含另一聊天的工作树编辑。保存的是实际字节与SHA，未提交其原架构草稿、原tasks或整份umbrella编辑。

按D111/D121/D137/D138/D139、组成正文§7–10、D99关机正文以及四份逐片implementation-plan解释合同。13个计划路径当前不存在，是字面路径事实，不能据此证明全仓没有同义模块。Luna仅核对切片、状态、文件、Cargo和资源参数，不代替架构判断。

直接入口事实来自冻结字节和独立资源清单。后者另存19个读盘输入的原字节，其中10个与162核心输入重叠；其采集前后及归档时SHA稳定，但不把它们追记成六条strict执行时的额外guard或测试：

- `apps/src/bin/snapshot.rs:34–62`、`rollback.rs:34–60` 消费旧GO/argv及VFS命令。`sos-services/src/bin/service_vfs.rs:1560–1603` 调用lorefs snapshot/rollback并回复文件树结果，没有在这两个入口收集VFS+safe+Env+Assembly tuple或推进assembler多owner管理journal。不能以同名命令代签H2/H3。
- `shared/src/raw_store.rs:2277–2339` 已验证Open/RecoverOpen/Close的session转换。正式 `system-services/src/bin/raw-store.rs:423–522` provider dispatch覆盖describe/read/object/ref/release，未包含机器关闭协调或Close请求；`close_snapshot/close_invocation_result:4539–4560` 关闭的是IPC对象。存储格式支持Close不等于I2真实关闭consumer。
- `hivebase/src/lib.rs:749–750` 的旧rotation停止secondary后执行SRST；`trap.rs:451–458` 将旧VS SRST导向该路径。它们属于旧POC，不能代签I1的受权MachinePowerControl、ShutdownCommitted、两workspace收口或I3实际资源核验。
- `verify-formal-c4-qemu.py:259` 固定 `-m 512M -smp 1`；正式boot拒绝claim_init_hart的入口会halt。现有C4参数/transport证据不是D121 enabled=online=schedulable的M1矩阵。计划中的M1 harness/verdict尚未在指定路径出现，不能写出虚构的已完成命令。
- 当前boot/kernel Cargo仍有独立旧main和feature-gated formal bin，旧run.sh仍装配固定loader并提供interactive模式。K1明确等真实J3清单后才一次切换；并行构建路径在当前阶段有既定owner，本轮未把它们提前报作新的兼容架构缺陷。

Atlas scoped explore核对raw provider dispatch的一个serve caller及26个outgoing关系，归档输出只展示其中3个callee示例；它不证明关机全仓call closure或语义不存在。cached搜索和物理行号有偏差时，以归档字节为准。审计期间错误猜测两个raw runtime文件及一个旧scratch目录的只读定位返回RC2，属于observer定位错误，已改用真实入口；不列为OS失败。

## 逐项合同与必须取得的出口

以下MC编号接续上轮MC01–33。`组成`指 `docs/architecture/lifecycle/m1-runtime-composition.md`；各条均以相应implementation-plan的同名标题为合同，不新增第二份进度账本。

| ID / 切片 | task/spec、owner与提交点 | 当前判断及实施出口 |
|---|---|---|
| MC34 / H1 | D137/D139、组成§8；assembler有界目录与单笔管理operation | 待branch/snapshot目录唯一codec、授权、CAS与幂等consumer；tuple包含Assembly、VFS data/safe及Env，不含凭据、session/tmp。lineage摘要不自动强引用整个父历史；完整child closure由owner枚举，fork不创建User/Workspace/membership。验T1错scope/目录满/first-winner/reply-loss。 |
| MC35 / H2 | H1+E2/E3/E4/F4；静止cut后保留全部引用再发布 | 旧lore分支不能代签。先停新launch/mutation、停writer并settle unknown写，再由各owner返回exact durable revision；fork有独立写Head、初值相同、不会自动激活。operation由服务持有，发起用户命令退出后仍可重登查询。验每CAS切点、真实两侧独立写、同盘T6两个分支恢复。 |
| MC36 / H3 | H2+D4/G2；durable目标tuple+commit决定先于owner切换 | 待关闭旧激活/D90、多owner幂等切换、联合admission barrier。决定前无可见选择改变，决定后只forward-complete或停诊断，不能各取latest拼混合态。保持当前凭据/membership，旧handles/session不恢复。验各owner切换及最后barrier断电、重新认证后的数据/env/assembly一致。 |
| MC37 / H4 | H2/H3+E4、D133/D137；实际CoW成本及保留账 | 不能从CoW格式推导零开销或“4KiB小写只花4KiB”。测content/metadata/journal/retention/raw charged bytes、大文件随机小覆盖及inline小文件；同scope节点不因BranchId复制，读深度不追父lineage。父逻辑删除不伤子/live reader，满盘不伪refund。T3/T6记录实际放大和容量，物理GC/merge仍后置。 |
| MC38 / I1 | D99/D138/D139、D2管理grant；HiveBase提交机器power operation并关新准入 | 旧guest SRST/exit不满足该合同。待typed request/observe、machine epoch/action/deadline/重复查询与全机barrier；先接受并终结管理请求，不能等其自身退出。shell exit仅关闭用户会话；错代/无权不reset，新launch/admission/mutation关闭而已commit业务收尾。验权限、并发、重放及普通Action consumer。 |
| MC39 / I2 | A4/B4/BP3/C4/D4/E/F、已settled H；实际停止依赖与Close | 停止图必须按“仍需要谁”构造，不能机械反转StartAfter。顺序是输入/用户→必要VFS/Env/assembler持久结果→normal Audit cut及支持/根→SYSTEM业务及Audit cut→raw Close/Flush→剩余根/transport。provider活到收据被消费；unknown/timeout/flush失败不可Clean，最终尾部不重开store补审计。验真实收据、provider死/回复丢失/超时与同盘Closed。 |
| MC40 / I3 | I1/I2；唯一HS ResetCommit与实际资源核验 | 待普通power Action→HiveBase核ShutdownCommitted和全部实际收口→SRST；不能凭guest payload或harness kill成功。ClosedClean只是此前数据关闭事实，之后根故障使runtime Unclean，并不要求失效store再写最终见证。reboot同machine generation，boot slot更新另行处理。验poweroff/reboot/重登/同盘、Close后故障及唯一HS调用入口。 |
| MC41 / J1 | A–I真实出口+BP5、D111十二项；统一工件身份与M1 harness | 现有C4/host模型不能代签。待同一Git/toolchain/ELF/profile/manifest/trust/raw/QEMU/harness的enroll→登录shell→包/文件/env/pipeline→snapshot/fork/rollback→power→原盘重启。禁止注入身份/session或拼日志；unknown/timeout不算预期失败。新verdict正反测试、实际commit切点与坏图离线恢复后真实启动都须留原RC。 |
| MC42 / J2 | J1、D121、B4/A3/E4/F5实际预算；同一构建资源矩阵 | 待min-supported/256MiB/512MiB/1GiB、smp1/2/4及不同block容量，低于minimum结构化拒绝。核导出DTB、enabled/online/schedulable、每hart normal负载、两kernel+HS frame集合/commitment守恒及Audit/IO预留；scratch盘首/中/末合法LBA与末尾越界。host/cross多node/range/translation不能被单range QEMU取代。各故障层/容量/无熵/T6另记实际覆盖，不改常量或删hart迁就case。 |
| MC43 / J3 | J1/J2全适用项通过；真实C6 Git锚点、旧断言逐行迁移及回退排练 | 当前未交付真实删除清单或C6出口，不能提前生成未来SHA。逐行标记retain/equal migration/new-contract replacement/delete，绑定exact文件/符号及替代证据，冻结旧POC对照；clean checkout排练整个C7变更回退。未替代不变量不能因难测删除，也不保留runtime bridge。证据引用可独立提取，target不是唯一副本。 |
| MC44 / K1 | J3真实清单/锚点；一次production cutover | 待按已验清单让formal成为唯一默认build/boot/test路径，删除旧0–12/Message/PID/W-block/FAT exec/QEMU loader authority与旧dispatcher等exact范围。本轮不臆造全仓删除清单。超出清单的新债务拆片，失败整体Git回退；cross/ELF门和旧断言替代证据不能被删入口绕过。 |
| MC45 / K2 | K1；clean checkout正式默认入口全复验 | 待重新固定切换后工件身份并复跑J1/J2适用正常/故障/同盘/受控reset矩阵；stage-only/test-generation可用不满足production。不能复用删除前输出作新证据。十二项D111全部须有正式公开用户路径，失败按J3锚点整体回退并重验。 |
| MC46 / K3 | K2全绿；唯一进度账本和持久证据收口 | 待按实际成果回填plan/phase/M1，明确单normal/单seat和Thread、无网络/GC、异步Audit有界损失；留下可提取工件再清专属缓存。M1/C7完成不等于umbrella FINAL-2或长期AUDIT/DEV/FOCUS/WASM完成，不提前archive；链接/strict/证据索引须可复核。 |

H-R raw物理回收在总交接中明确后置，不计这13片，也不借满盘问题顺手引入collector。I2对H只要求当前管理operation已settled，不要求当时一定存在fork业务。I3最后reset不要求最终持久健康标记，与D138的最小数据边界一致；这些是已明确的设计选择，本轮未报为架构矛盾。

## 确认P2：旧验证驱动全局终止其他会话

`verify-normal.sh:14–15` 的 `pkill -f "net_echo.py"` 和 `pkill -f "qemu-system-riscv64"` 在本轮QEMU创建前执行，未限定child/PID/session/run目录。`normal_retry.sh:32–33/39` 每次尝试及1200秒watchdog用相同全局名称筛选；字符类只防wrapper自匹配，不建立owner边界。RUN_ID/OUT_PREFIX仅用于输出，watchdog自身有PID也不限制其kill目标。因此其他C4/formal验证或人工QEMU同时存在时，会进入可终止集合；该影响由原选择器语义和实际argv确认，本轮没有真实杀别的进程。

`run.sh:681–687` 创建tail、前台QEMU及echo并在普通返回时清理部分child；`1917–1933` 的验证分支已保存QEMU/timer PID并wait，但不能使外层全局选择器正确。实现应回到原创建者确定归属，补齐信号/失败/timeout的回收，且保留交互stdin。固定18001端口、共享日志/镜像及hardcoded目录属于可独立处理的工具隔离债务，不扩大本P2范围。

观察两种返回：逐字复制原wrapper，邻接run.sh为消费stdin的mock，PATH内pkill只记录参数、sleep不等待。child返回0和17、mock pkill返回0和1；两次均记录上述两条无scope argv、原8条输入和原返回码传播。mock未枚举或signal任何进程，normal_retry未执行。证据仅证明宿主wrapper选择/传播，不能证明QEMU启动或guest行为。新项目沿上述接缝修复并以无关child存活、本轮child全回收及原NORMAL consumer复验验收，不替代C5 power协议。

实施追踪（2026-10-04）：[进程归属项目](../../legacy-normal-harness-process-ownership/evidence.md)已完成脚本改造与8项宿主隔离回归；本机原 `./run.sh interactive-debug` 因缺少boot ELF在preflight返回1，未进入QEMU，故原NORMAL consumer复验仍未完成。以上不改写本次审计时的原始选择器观察。

## 验证和交付

umbrella、H/I/J/K四个change和新P2项目共6条原OpenSpec strict命令RC0；每条执行前后162输入SHA无漂移。两项宿主mock观察符合预期，**0次编译、0项原Rust测试、0次QEMU、0次真实signal、0份新签名盘**。这不是13项runtime PASS。上轮 [当前启动链复验](20261004-current-boot-revalidation.md) 的P1 checked-profile不一致仍由原项目修复；本轮未重跑该门，也不把旧C4链计为当前freshness或登录/app/deps验收。

[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/m1-persistence-cutover-20261004/manifest.json)保存冻结inputs.zip/索引、13项scope、完整命令stdout/stderr、mock原复制脚本/输入/参数、Atlas与两份Luna清单。未创建Cargo缓存；只新增本轮小型审计工件，不清理其他任务缓存。提交限报告、提案、证据和两处精确导航插入，产品源码及原task/spec未改。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/m1-persistence-cutover-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/m1-persistence-cutover-20261004/verify.py --current
```

verifier只读归档字节，不执行ZIP内代码或启动compiler/QEMU；`--current`另报输入/计划路径漂移，漂移不能被说成复跑结果。A–K计划切片现已逐项核对，完整OS审计和各原实施项目继续；不据覆盖表关闭总目标。
