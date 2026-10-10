# Native 客户端 trap 边界逐项审计（2026-10-03）

输入HEAD：`46ea957bc19e3cafce298184c706d005503763ea`。本轮补查 tasks 2.2/2.3/5.3与NATIVE-1的客户端接缝，依照[当前Native ABI v10.0](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)及明确继承的[v9.1](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)、D110、Startup/IPC合同逐项核对。C5仍为设计交接窗口；本轮只审计与立项，没有修改Rust、权威正文、ABI、锁文件、原task或签名启动产物。

确认一个P2：原始trap执行入口的Rust访存安全义务没有在公开API表达，归[独立提案](../../native-trap-rust-safety-boundary/proposal.md)，**PROPOSED；未实施**。其余下表范围未确认新的编码/解码实现缺陷。54项原有host tests通过；编译观察只验证原构造器可以接受无借用绑定的地址，不执行trap或错误访存，不证明guest UB或内核权限绕过。

## 1. Task/spec逐项核对

`trap.rs`指`crates/runtime-native/src/trap.rs`；`kernel_abi.rs`指原shared唯一wire定义。完整物理输入、声明和编号源码在[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-client-20261003/README.md)。

| ID | task/spec要求 | 当前实现、判定与证据边界 |
|---|---|---|
| NC01 | NATIVE-1/C5与host检查分层 | plan §NATIVE-1明确普通StartCommit/执行属于C5。当前客户端host测试不运行ecall；contract probe的host main为空。C4普通artifact/content准入与真实登录、shell、应用执行分开，原运行任务不勾选。 |
| NC02 | ABI exact revision与Startup版本分工 | shared KernelABIRevision=10；v10.0引用v9.1的未改wire，不启旧decoder。StartupContext另检查Startup ABI 2，不从文件名或entry宏的v1名字推导Kernel revision。已有版本/证据文字债务仍归原同步项。 |
| NC03 | cap/wait/current request同一canonical decoder | `trap.rs:51/:74/:1064`把每类请求编码为七槽，`:1350`重新decode并与预期结构全等。当前公开构造器不绕过此门；host typed roundtrip及shared各request tests通过，不证明kernel已执行effect。 |
| NC04 | handle形状与当前authority分开 | `:1340`只检查非零generation、known kind等形状。RawHandle数值和returned handle解码不是当前表、grant或revocation证明；真实dispatcher另行解析。没有把形状判断当authority准入的客户端分支。 |
| NC05 | ProcessSelf snapshot有限、立即copyin | `:147`要求Process形状、非零地址、1..480、checked_add及有限canonical deadline；共享decoder同样固定。内核Ordinary/current residency门沿既有uaccess审计。本轮未执行copyin；Rust source寿命另归NC25。 |
| NC06 | Endpoint.Receive固定copyout shape | `:233`限制地址/容量到header..max、checked_add、有限deadline，Receive/2inline/零attachment/INVALID descriptor精确编码。`formal_runtime.rs:7708`取得Write permit，`:7750`调用原precommit writer；copyout真实store边界归NC25。 |
| NC07 | FaultReceive/Reply独立wire | `:261/:286`固定192-byte输出、零deadline与typed Buffer reply；成功delivery精确`[192,0,0]`，FaultReply outcome/detail按已知组合验证。对应原test通过，未执行真实fault capture/receive/reply。 |
| NC08 | Invocation Cancel/TakeResult/Close不混终局 | `:522/:536/:568`分别编码立即Cancel、零deadline有界TakeResult与观察Close；Close不自动取消。delivery长度与尾零验证后仍需decode原result envelope。原IPC终局及D90审计不在本轮重复验收。 |
| NC09 | AuditDrain typed 656B例外 | `:118`固定AuditStream、Receive、2inline、零deadline与656B；success只接受`[656,0,0]`。production `:10930/:10946`验证exact writable permit并完整copy后consume。它不扩大snapshot480B，也不是ByteSource/stdio。 |
| NC10 | Start/Send与服务descriptor匹配 | `:307`禁止Receive/meta误用，有限deadline、count、Buffer形状均经同一decoder。MM/block/entropy/Random/RawStore wrappers按原请求匹配descriptor/attachment；Random/RawStore typed shape tests通过，未启动provider。 |
| NC11 | ReplyCommit provider status不作deadline | `:583`把完整u32 provider status置a2、a3=0、两inline及descriptor iff attachment；shared `:3090`同样约束。typed业务reply进一步绑定operation/known status；transport success不代替provider success。 |
| NC12 | StartPermit commit/close与等待观察分型 | `:749/:774`固定有限Commit及typed Close；StartCommitResult要求非零epoch/sequence和尾零。copyable客户端值不克隆内核StartPermit，Wait观测也不授予Commit。既有终态Close寿命修正仍由原提案持有。 |
| NC13 | MemoryControl descriptor与当前feature roster | `:824`只传immutable Buffer，`:844`先查op7支持集。此次默认feature tests实际验证未开放op7时UnsupportedOperation，未启c4-memory-import，不能当作完整匿名事务成功证据。C4生产事实仍引用原门。 |
| NC14 | Device映射/绑定回包绑定原descriptor | `:951/:990`构造typed Buffer请求；success helpers精确对照原mapping/binding key、VA/length和alignment，ACK/Unmap要求尾零。host shape测试通过，不证明MMIO/DMA硬件或新的binding授权。 |
| NC15 | WaitMany与sleep零count分工 | `:1119/:1143`分别要求typed Buffer与1..MAX count，或0 count/INVALID Buffer的有限sleep。result验证本次expected count及index界限。原three tests通过，未执行scheduler park/wakeup。 |
| NC16 | WaitOne bitmap与醒来后的level | typed StartPermit/Invocation/Endpoint/Audit/Device wrappers检查对应handle/interests；typed成功decoder要求key/index形状和已知mask。允许sequence变化后readiness=0，原cleared-readiness/MM-fault-bitmap测试通过，不误判为无效成功。 |
| NC17 | shared Atomic wire不代签客户端或硬件支持 | shared `:3180`含AtomicWait/Wake形状，私有wait编码也有对应分支；当前完整公开构造器清单没有独立Atomic helper。原shared shape tests不证明真正atomic memory读取、wake或普通Thread路径已开放。 |
| NC18 | CurrentExecution digest/状态/秘密source分工 | `:1064`把digest按LE八字节分槽；shared拒绝全零/脏tail/非法MM stage。BootInstallFaultReplyKey source仅为当前用户地址，经内核Entropy/SystemSecret门同步读取；其Rust读取义务归NC25，不把地址当可转移authority。 |
| NC19 | outer KernelStatus全宽检查、失败payload清零 | `:1985`用原u64 decoder拒绝未知status；已知失败且payload非零为NonCanonicalFailure，Success才保留三word。原unknown/status/tail测试通过，没有u64缩窄后误认已知status的当前分支。 |
| NC20 | 返回对象形状不伪造授权或终局 | Snapshot/Invocation/Receive分别检查返回handle kind、长度与尾零；RawStoreInvocation还绑定原request再decode信封。公开KernelCallSuccess words可供host fixture构造，属于authority-free data，不是kernel receipt或RAII owner。 |
| NC21 | Buffer/Import描述地址只为观测 | `:1660–1759`沿shared decoder或本地checked bounds检查page/8byte对齐、长度、rights、revision高位；返回地址没有Rust引用寿命。真实使用者应遵守原live-owner/custody边界，不能因decode成功直接保持长期借用。 |
| NC22 | wait sequence/observation仍由原机制验收 | 当前decoder验证index/mask并保留sequence；它不独立认证source identity或保证Terminal/ACK状态机正确。既有WaitCore两处确认问题归原wait提案，本轮不以54项绿色编码测试将其关闭。 |
| NC23 | Clock结果epoch与tick overflow | `:1959`要求非零且不超u32的epoch、尾零；checked_add_ticks拒绝overflow，保留exact epoch。Clock.Now零deadline是其固定schema，不与Start/业务finite deadline统一改写。 |
| NC24 | Startup原始寄存器解析已显式unsafe | `runtime-native/src/lib.rs:49`要求kernel发布的process-lifetime immutable readable mapping；borrowed parse持有正常lifetime并检查revision/长度。先形成raw slice的路径受原unsafe caller合同约束，不误报为安全parser可任意dereference。 |
| NC25 | 原始trap执行须承担Rust访存义务 | **确认P2**：`:2081`公开safe invoke执行含裸地址请求，现有SAFETY注释只援引canonical wire/kernel authority。无lifetime的TrapCall可安全来自不可变借用或已结束作用域的存储；kernel Write permit不能补Rust alias/liveness。详见§2，独立提案未实施。 |
| NC26 | 迁移必须核真实调用方、不能新建safe旁路 | 实际消费者为assembler/package、identity_runtime/assembler_prepare、feature-gated memory/heap及probe；其中函数项还被传给FnMut seam。部分owner/heap入口已有unsafe合同，应接合其原证明；不能将全部调用包一层无条件safe adapter。本轮未迁移任何调用。 |

## 2. 确认问题与最小修正范围

`invoke(TrapCall)`当前是safe。`TrapCall`两个私有字段只有call class和数值words，并且可Copy；Receive等safe构造器接受`u64 local_va`，不保存源/目标borrow。实际kernel Receive和TakeResult在当前用户可写映射取得permit后，进入`copy_to_current_user_part`的extern leaf store；AuditDrain也在production route执行完整copy。

因此，在有效live handle、可写resident映射及可交付请求存在时，一个完全safe的调用方仍能提交从不可变Rust借用导出的地址，或先结束原storage寿命再提交遗留地址。kernel可以排除未映射、错Process或readonly页，无法判断该地址此刻由哪个Rust对象占用及其活跃别名。缺口是libOS公开safe API的soundness责任表达；本轮没有观测实际错误store，也没有证明跨Process、权限或grant绕过。

Rust安全代码与unsafe实现组合必须维持对象有效性和别名约束；inline asm的默认memory effect并不会取消这些义务。语言依据为[Rust Reference安全/别名规则](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html#behavior-considered-undefined)及[asm与FFI相同的访存规则](https://doc.rust-lang.org/stable/reference/inline-assembly.html#rules-for-inline-assembly)。此处按明确的一般规则判断，不声称完整Rust别名形式模型已经确定。

仅编译observer使用原runtime-native库与`#![forbid(unsafe_code)]`：一个函数从`&[u8]`构造Receive，另一个将局部480-byte数组地址编码后返回TrapCall。两个函数均通过host metadata编译，**从未执行**；观察只证明当前类型没有阻止这两种地址来源，不是guest访存或UB复现。原始invoke只在scriptos target启用，host observer没有调用它。

最小方案是在原raw执行入口表达unsafe合同，逐个结合原caller-owned数组、snapshot source、owner-window和heap/custody义务迁移实际调用点。请求编码/返回codec继续safe；不新增borrow registry、executor或第二个trap入口。详情及五项未实施任务由[该提案](../../native-trap-rust-safety-boundary/proposal.md)持有。

## 3. 本轮实际证据与限制

两条命令均只执行一次，`--locked --offline`、默认features、独占Cargo target：`runtime-native --lib`通过15项（14 trap、1 StartupContext），`shared --lib kernel_abi::tests::`通过39项（另178 filtered）。Root逐个解析原stdout并与冻结源码的54个test名称、属性行和函数行对照；没有失败、ignored、零选或把filtered项计作通过。

盘点23项来源，执行前冻结174个物理输入，含34个已有dirty tracked文档；两个命令的每次前后SHA与冻结一致。开发指南和D066/D110表在测试后另存两项supplemental输入，不倒写成测试前检查。Atlas先open再scoped search/calls；局部空caller只记索引限制，真实消费者从物理源码确认。

observer首次用rustup stable rustc链接Cargo生成的shared rlib，因Homebrew compiler metadata差异报E0514；原stderr保全，没有执行observer。随后用同一Homebrew rustc编译原runtime-native lib，再编译observer metadata，两条RC0。这三条是编译观察，均不计入54项tests。Root最初把相对stdout_path当根目录路径的读取错误也记录，修正读取目录后独立核验，没有重跑tests或覆盖原日志。

原始命令、时间、返回码、完整stdout/stderr、物理声明、编号source slices、冻结输入和核验器在[Git证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-client-20261003/manifest.json)。只有本轮新导航插入归本次提交，原34份并行文档字节保留；实施与任务状态没有调整。

专属Cargo target与observer临时编译产物由本轮精确清理，读数见[cleanup](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-client-20261003/cleanup.json)。没有新增启动签名、私钥读写、QEMU、RV64目标构建或hardware memory effect。54项host检查不能关闭原kernel register/fault、普通多线程/SMP、C5登录/shell、普通应用及 `/app`/`/deps`运行门；全OS持续审计仍在进行。
