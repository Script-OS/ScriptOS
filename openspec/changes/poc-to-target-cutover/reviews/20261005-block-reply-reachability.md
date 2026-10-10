# Block 后置复核与有效 Reply 可达性审计（2026-10-05）

本轮按原 tasks 5.2/5.8、Device §6.1、RawStore §6，以及 `block-unavailable-effect-contract-reconciliation` 原 1.1–1.3，追查 B20：设备 Write 已完成后，Buffer 复核失败能否在仍有效的 Invocation 中交付 `Unavailable`，进而让 RawStore 恢复旧 owner。核对20项，排除了若干具体候选路径，但**未证明该错误恢复在正式运行中可达，也未证明所有可能路径不可达**。B20继续待证，不新增实现修复项目、不修改生产代码或原任务勾选。

审计与8项既有宿主测试绑定提交 `a1976e330f2a5b1512a3d3765263c3b0bfb46d65`。并行实现先后修改了若干源码；初始冻结、后续 workspace 冻结与漂移重采样分别保存。测试副本的552个文本路径全部与基线 Git blob比较，仅在副本内恢复3处并行 WIP，另从同一提交补2个 machine profile 源。未把尚未提交的 bulk-profile 修复混入结果。详见[证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/block-reply-reachability-20261005/index.md)。

| ID | task / spec 接点 | 源码结论与证据边界 |
|---|---|---|
| BR01 | 原5.2/5.8；effect合同1.1 | `block-driver.rs:460–524`保留两种复核：发布前失败撤回Staged并返回Unavailable；Success/DeviceError之后的复核失败也会改成Unavailable。后者是候选分支，不等于已证明有效回复可达。 |
| BR02 | Device §6.1；RawStore §6 | 已Dispatched的Write不能用普通Unavailable授予零效果恢复；Read禁止向失效窗口copy，Flush无Buffer复核。18f27e7c仅同步合同，既有源码分支仍在；本轮不宣称该合同项目修好了运行实现。 |
| BR03 | Native Buffer真实dispatcher | `formal_runtime.rs:8391,8999`→`production_runtime.rs:11075`→`lifecycle.rs:25023`→`objects.rs:503`→`buffer.rs:1010`。最终接收者为真实BufferArena；Atlas缓存仅作定位，实际冻结源码为依据。 |
| BR04 | canonical调用边界 | `runtime-native/src/trap.rs:207`构造零inline、零attachment、INVALID descriptor的Blocking请求；结果只有三个寄存器word。本调用不从driver提供的GVA读取控制descriptor，也不执行新的user copyout。不能借其它uaccess fixture推导这里的失败。 |
| BR05 | deadline/epoch | `route_buffer_describe_local_window`先拒绝epoch不等或`now >= request deadline`。driver使用adapter保存的原deadline，RawStore Start及descriptor也使用同一deadline；正常请求没有单独延长复核等待窗口。 |
| BR06 | Buffer grant期限 | `block_service.rs:234`按本次调用原deadline编码Borrow attachment；`capability.rs:1582`对source grant做restrict，不能延长parent deadline。source lease不足以覆盖本次调用时，准备附件便拒绝，不能据此制造正常路径上“provider Buffer先于原Invocation过期”的例子。结论限当前RawStore编码器。 |
| BR07 | operation budget | `security/src/lib.rs:184`的permits是无副作用的固定成本比较，`lifecycle.rs:25053`请求1 unit。ceiling=1不在初次Describe后递减；多次复核不会单凭这项上限耗尽。它不代表I/O字节配额或CPU预算。 |
| BR08 | Published binding | `BufferArena::describe_local_bulk_window`从Live Bulk的固定binding取provider mapping/base、length和mode；Published时校验exact provider及AddressSpace。没有“接收一个新GVA后替换baseline”的入口。此项为源码核对，不是实际页表访问证明。 |
| BR09 | 独立epoch撤销候选 | `BufferArena::revoke:1914`拒绝仍有效的Published/Terminating/TerminalClosed Bulk；`revoke_caller_owned_bulk:974`只允许CallerOwned。同一正常Published bulk不能用这两个原始入口独立改epoch，再保留原custody去回复。不能把test-only epoch修改当生产调用。 |
| BR10 | 本地Handle候选 | `HandleTable::resolve:777`只做slot/type/rights；local Restrict/Close可以使以后查表失败，但当前Block sole-thread serve/execute没有对活跃request Buffer进行这些操作。ordinary dispatcher也没有Buffer Restrict/Duplicate路由。generic机制允许的测试操作，不是当前driver控制流。未来consumer变化需要重审。 |
| BR11 | adapter漂移候选 | `device_data.rs:832–870`从exact active transfer取原Buffer/原deadline，比较fresh与首次kernel observation；失败不覆盖baseline。execute中没有Receive、transfer release或generation reuse；device completion本身不回收该关联。直接注入其它observation只能测试拒绝规则。 |
| BR12 | Cancel/已完成仲裁 | `InvocationAuthority::preflight_terminal:3118`只允许Pending；已取消、已到期或provider死亡的Invocation不能再赢ProviderReply。宿主单终态测试通过；它与完整bulk/VM清理不是同一个测试。 |
| BR13 | Reply期限仲裁 | `prepare_reply:2413`对同一live deadline重新判断；在deadline边界及epoch不等时形成transport结果，忽略provider status 7。本轮各跑一项deadline/epoch测试与deadline前provider结果正向测试，均通过。没有通过滚动续期交付普通Unavailable。 |
| BR14 | current/启动身份失败 | Describe的ordinary rebind与Reply的active-provider gate都复查当前Process/Thread/AS及启动事实；Reply还查PM/MM Ready、整代health、handoff/control阶段。失去这些事实不能只凭保存的ReplyHandle继续发布body。此项只列实际共同检查，不断言两个gate完全等价。 |
| BR15 | 终态准备与恢复 | Buffer进入Terminating后Describe返回WrongState；lifecycle Reply组合先固定IPC结果、准备bulk/VM，再经最后重验提交。准备失败走统一abort，恢复Published。真实BufferArena的abort恢复测试通过；其mapping closure receipt由test constructor提供，不是硬件PTE/TLB回执。 |
| BR16 | Reply真实性 | `production_runtime.rs:9433,9841`、`ipc_core.rs:4331`检查live Reply grant、provider/Endpoint epoch、caller/provenance、两个表snapshot和terminal preview；提交之前联合bulk mapping证据。单独调用InvocationArena的prepare_reply不代表完整formal ReplyCommit已经通过。 |
| BR17 | RawStore实际consumer | `raw-store.rs:4467`用原deadline编码descriptor及Start；`call_block_once:4448`区分provider reply与transport/delivery错误。`write_runtime_page:3279`仅在尚未记录成功Write时把typed Cancelled/Unavailable作为普通失败；transport、malformed、DeviceError及CompletionUnknown走Fatal。这说明错误分类的影响，但尚缺BR01后置错误到有效body的整链证明。 |
| BR18 | 清理与业务结果 | `finish_block_invocation:4502`保留snapshot/Invocation关闭失败；Block `commit_reply:1005`接受deadline/cancel/stale/already-completed作为终态处理，并在之后release transfer。它不把失效Reply转成新的provider成功，也不为RawStore伪造零效果凭证。 |
| BR19 | 本轮宿主证据 | 8项唯一既有Buffer/Invocation测试，各执行一次，8/8通过；测试源未添加或改写。首次重构脚本字段错误发生在编译前；第一次Cargo构建缺machine profile，RC101；补同提交2个.rs后第二次构建通过。失败日志与修正输入均保留，不能将失败尝试算成额外通过测试。 |
| BR20 | 剩余证明及立项门 | 尚未在完整formal dispatcher＋真实bulk/VM终态中证明所有寿命失败原因的穷尽性，也未执行post-I/O故障guest。不确认新可达bug，不抹掉候选分支；将来若有独立原因能在Write效果后失败Describe而仍赢有效ProviderReply，应独立OpenSpec修复，保持原deadline、状态编码和owner恢复权边界。 |

本轮8项测试只运行host默认feature的机制；未执行C4 feature矩阵、RV64构建、签名、QEMU、实际Write/Flush、PTE/TLB fence或guest ReplyCommit。原RE05注入Unavailable的执行器测试仍只证明consumer分类，旧B19观察漂移测试仍只证明adapter拒绝，均不计入本轮8项。

这一轮没有新增确认缺陷。现有C4出口证据与本次有限审计分别有效；当前正式启动、登录、shell、普通应用及`/app`/`/deps`不由这8项宿主结果签收。整体OS审计继续，30bddf99 VM topology、a1976e33 checker及后续并行实现收据需要各自独立复核。
