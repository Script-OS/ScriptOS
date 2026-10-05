# Ordinary资源策略：额度、承诺和实际消费

> 2026-09-09，4.2，临时§110。按用户授权采用推荐方案。
> 本文固定持久输入；当前host检查不分配资源，不新增kernel或HiveBase账本。

## 三类现有数字不能互换

LaunchAuthorityScope的draft_budget只计未finalize launch，resource_budget只计这些draft的
staged handles。InvocationBudgetSet的CPU/resident/I/O四维则是单次调用reservation及
active累计上限，terminal归还reservation，不代表已花掉的CPU/I/O自动归零。
HiveBase inventory说明物理容量，不是workspace、用户或包的授权额度。

持久ResourceLimits分开以下量，整数不跨维相加：

| 字段 | 单位与含义 |
| --- | --- |
| period_ns | CPU/I/O共同计量周期，非零纳秒时长；不含本代epoch或窗口序号 |
| cpu_time_ns | 每周期所有被归因CPU执行时间之和，纳秒，非零；多核可大于period_ns |
| io_bytes | 每周期实际提交给数据面设备的I/O字节量；零表示不允许提交 |
| virtual_pages | 同时占用的4KiB虚拟页数，含已reserve但未commit区间 |
| preserve_pages | 同时存在的Preserve commitment页数 |
| resident_pages | 同时计入该owner的resident页数，包含reloadable与Preserve驻留 |
| io_queue_entries | 已prepare/提交而未按原设备事务回收的I/O队列项 |
| processes | 同时占用且尚未完成原回收事务的Process，包括draft/prepared/exiting |
| threads | 同时占用且尚未回收的Thread，连同其stack/FaultWait等配套资源准入 |
| handle_entries | 同时占用或预留的handle表项，包含staging与结果预留 |
| inbound_invocations | 本域全部provider接收位置共同占用的非terminal Invocation项 |

除period/cpu外的零值允许表达禁止使用该类资源。它不让选中的普通Native实例跳过
首Process、首Thread和全部启用initial槽；host能从现有输入证明的这些最小需求必须满足。
Native入口至少需要可见、已commit且resident的非空初始栈，故三类页额度也不能为零；
这个必要下界不代签真实layout的完整页数。
有provider接收槽的实例至少允许一个inbound Invocation。RawHandle最大槽号、固定arena
槽数、线程内核stack大小等实现容量仍由本代profile单独检查，不把槽位地址当占用数量。

virtual、commitment、resident互不蕴含：logical zero可以已commit而尚未resident，reloadable
sealed page可以resident而没有Preserve commitment。不会按resident额度推导可承诺内存，
也不要求这些独立上限彼此相等。MM仍须在首次可写前取得原commitment receipt；具体
初始映射、栈、ENV与内核元数据所需资源必须在真实layout/activation门联合预检。

## 层次只是共同的上限

同一Native组合包含显式workspace行、(workspace,user)行和逐instance行，分别绑定已经
检查的Deployment域。workspace表覆盖全部实例；User表只覆盖真实User realm，不为
SYSTEM 添加 UserId=0 或伪 User 行。两表按原数值键严格排序，不能遗漏、重复或加入
无引用行。instance表与原Native输入顺序恰好对应。

同一workspace内period_ns完全一致，User 的 CPU/I/O及全部占用上限从workspace到User
到instance逐项不增大；SYSTEM instance 直接受同一workspace父行约束，不取得 BootRoot
reserve 或无限额度。不用不同周期的平均比值证明可收窄：平均速率相同也可能允许不同burst。
不同workspace可以明确选择不同周期。没有从当前Clock读取默认周期或自动填充quota。

这些数字是ceiling，不是提前分配或保证能同时兑现的reservation。因此多个child的
上限总和可以超过parent；每次真实占用/提交必须在原owner共同扣父子账，不得仅检查
各child。反过来，具体Preserve commitment一旦成功，就必须获得可靠容量担保；不能
拿“允许overlap的ceiling”允许已承诺内容无担保overcommit。

PackageInstance/部署显示键、Process数量、provider接收槽或新Assembly都不能创造第二份
workspace/user额度。跨generation恢复和reconciliation须重查原owner的实际占用、旧
commitment与回收receipt；当前授权membership/source grant也不因静态行的非零ID成立。
本表保留完整层次和原值，不把所有输入压成一个effective digest。

## 周期和消费的运行契约

周期按当前BootMonotonic的连续时间推进，持久policy用纳秒避免把平台counter频率嵌入
授权。runtime只能用已认证timebase换算；不能假定QEMU频率、把maximum_call_ticks当
CPU周期，或把wall clock作为quota时钟。同owner同周期使用同一窗口起点；派生新进程、
新版Assembly、前后台切换或freeze不重置窗口。CPU是所有实际Running区间的可归因执行
时间之和，不能计入Waiting或用wall elapsed冒充CPU；跨窗口执行必须在原scheduler门
分段计入，未用额度不结转。换算以该owner累计counter delta核算，不能反复对微小分段
向下取整制造免费执行。不能证明Clock连续性时沿原generation终止规则处理。

同一owner跨Assembly修改周期/额度时，旧窗口、已消费量和未完成占用如何迁移，仍须由
真实policy切换事务固定。当前单个静态组合无法证明这种跨版本转换；不能仅因新规则
通过checker就重置计量或替换active账本，这也是ordinary激活门的待完成项。

I/O按设备数据面实际提交的字节计量，含实际块对齐成本；已提交后失败、Cancel或未知
完成不退回本窗口消费。重复观察同一次提交不重扣，新的硬件attempt有新的实际成本。
queue占用与字节消费分开，只有原device/quiesce事务回收才释放queue项。窗口推进不
归还resident/commitment/queue/Process等存量，也不释放未完成Invocation的reservation。

Invocation的现有四维预算继续表示该请求最多可以消费的授权预留。实际CPU/MM/I/O
必须同时满足请求剩余额度和相应稳定owner的全局规则；terminal只释放未用预留，不能
把已消费事实抹掉。provider身份不变，delegated执行的charge context必须来自可信
调用链。跨workspace物理hosting约束与逻辑ChargeOwner还须分别验证，不能把provider
自己的User当origin，也不能只给provider一个无限全局池来掩盖来源预算。

静态checker不把per-origin Invocation规则与这些不同时间范围的量直接取min，也不
按client数量推导总资源。资源消费接线仍须固定trusted执行区间/调用关联、实际usage
receipt、跨owner联合提交及D90回收，再放行ordinary激活；当前只有reservation ledger
不是这些运行义务已完成的证明。SYSTEM恢复reserve由原BootServiceSet独立保留，普通
ResourceLimits没有SYSTEM借权、reserve选择或无限值标记。

## 本轮host检查边界

NativeDeploymentBindings借用已检查的NativeCapabilityBindings，验证上述完整层次、周期、
逐维收窄和已知初始最小数量，保留全部原始规则供完整Assembly/相关实例身份使用。
不创建新的workspace、User、授权对象或当前账本，不分配Process/MemoryObject，不生成
wire/hash。隔离属性的当前认证、来源授权、周期实际metering和完整identity仍须联合完成。
workspace 隔离选择现由[Native 部署域设计](native-realm-design.md)补齐（临时§111）。
