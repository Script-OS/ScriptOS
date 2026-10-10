# RawStore 提交执行器逐项复审（2026-10-04）

源码冻结基线 `1d1c78876623d2f123306a8d2fa219d221f9d176`。本轮补原 RawStore 报告 R13/R14 中只作静态核对的 runtime executor，按原 5.2/5.8、STORE-1/DEV-1 与持久化 §6 核对20项。确认一处 **P2 文档效果语义歧义**，独立立项 [Block Unavailable 合同同步](../../block-unavailable-effect-contract-reconciliation/proposal.md)，3项任务未实施；没有确认新的生产可达实现缺陷，也没有修改产品代码、原 task 勾选或架构正文。

完整保护下7项宿主观察通过，覆盖25个脚本化 I/O 场景及4种 page/block geometry；前期同7项各执行一次，共14次测试执行、7个不同测试名。真实 formatter/mount/shared planner 参与编译和执行；五个原执行器函数体原样摘录编译。Block callback、owner mapping 和 transport 由审计 fixture 替代。没有 RV64、QEMU、实际 Buffer custody、硬件或掉电运行，不代签当前启动、登录、shell、普通应用与 `/app`、`/deps`。

## 1. task/spec 与证据范围

权威为 [persistent RawStore §6](../../../../docs/architecture/storage/persistent-raw-store.md)、[Device §6.1](../../../../docs/architecture/system-services/device-and-resource.md)、[raw-store v1.1](../../../../docs/interfaces/storage-formats/raw-store-v1.1.md)及原 [tasks](../tasks.md)。原 5.2/5.8 的已勾状态有其既有 C4 证据，本轮不重新关闭、重签或改写它们。[前次 RawStore 审计](20261003-persistent-raw-store.md)的101项原测试和[Block 审计](20261003-block-data-plane.md)的34项均不是本轮重跑数。

本轮执行 `commit_runtime_generation_plan`、`commit_generation_plan`、`write_runtime_page`、`flush_runtime_block`、`page_block_range` 五个完整原函数体；三个原 executor enum 与原 bootstrap-stage enum 同样摘录，共9段。摘录不带外围 `cfg`/`inline` 等属性，host harness 提供原类型的实际 imports 与替代 callbacks，不能称为正式 bin 的全模块编译。4个原 packaging 模块通过绝对 `#[path]` 原样编译；shared raw-store-format 与 runtime-native 使用实际本地 crate。

每个 I/O 场景使用独占16MiB host 文件，经原 formatter、原 mount、实际 BootSession plan 的 setup 到 Open generation 2，再从空 Object/Ref/Receipt 状态经实际 mutation admission、NotFound receipt COW 和 `RawStoreReceiptOnlyPlan` 发起 generation 3。setup 的 BootSession 写入由审计 helper 完成，不执行 executor Bootstrap 分支。因而这不是 Put/Object/Ref 全业务矩阵，也不是 boot root Ready 验收。

## 2. 逐项判断

| 条目 | task/spec 与实际代码 | 判断与证据 |
| --- | --- | --- |
| RE01 | 5.2 / operation-neutral writer；`raw-store.rs:2418,3164` | 唯一执行器消费真实 `RawStoreDurableGenerationPlan` 表面，实际 ReceiptOnly plan 没有另造持久化序列。其他 plan 只作泛型调用静态核对。 |
| RE02 | §6 write-set、transaction 的顺序；`:3164–3241` | 成功场景逐页核原 plan renderer 的完整字节与 offsets，顺序为2页 write-set→transaction→Flush1。不是仅计调用次数。 |
| RE03 | §6 inactive anchor / durable 线性点；`:3243–3276` | Flush1 后才写 actual inactive anchor，再 Flush2；host 回调的 Write/Flush 顺序与原 deadline 均受断言。真实缓存落盘顺序未执行。 |
| RE04 | §6 promotion/install；`:2437–2473` | 成功路径只调用一次真实 `promote_after_durable`，先 promotion 后安装 generation 3 owner，返回原 context；宿主重读文件解析出3。不能据此证明真实 provider cleanup 或持久掉电。 |
| RE05 | §6 原 owner 恢复；`:2440–2452,3294–3307` | 第一笔 Write 的 Cancelled/Unavailable 在零文件 I/O fixture 中，各调用一次真实 `recover_before_device_effect`，安装 generation 2 owner并保留 context。该证明依赖 fixture 的明确零效果，不证明 actual driver 的状态来源。 |
| RE06 | §6 已知 Write 后不得恢复；`:3308–3316` | 第一页 Success 后第二页依次注入6类非重试失败，全为 Fatal，mounted 槽为空，recover/promote均未调用。真实磁盘残页回收仍属正式 mount/device。 |
| RE07 | 5.8 Flush1 失败；`:3239–3242,3321–3333` | 6类非重试状态均 Fatal、无 owner 恢复或提升，未写 anchor；执行器不把已写 transaction 当成功提交。 |
| RE08 | 5.8 Flush2 失败；`:3271–3274,3321–3333` | 6类状态均 Fatal；host 文件在 anchor Write 后已可解析generation 3，但执行器仍不提升mounted owner或回复Durable。文件字节可见性不是Flush成功，也不是模拟掉电缓存。 |
| RE09 | §6 QueueExhausted 保持原请求；`:3290–3293,3325–3330` | 首次Write两次、Flush1一次backpressure，记录3次yield；Write bytes/handle/request及所有deadline保持，随后Durable。yield是计数callback，未执行真实等待或取消竞争。 |
| RE10 | 5.8 transport / cleanup 不证明零效果；`:3315` | 首笔Write分别注入DeadlineExceeded、ProviderDead和NonCanonicalSuccess，均Fatal、仅1次调用、不恢复owner。NonCanonical是callback返回分类，不是执行真实Close失败。 |
| RE11 | §6 page/block 几何；`:4328–4338` | 512/1024/2048/4096 byte block 下最后完整页合法，非对齐、容量末端及u64溢出被拒绝。I/O fixture实际只使用512-byte block。 |
| RE12 | §6 renderer/owner异常；`:3180–3190,3213–3225,3250–3261,2442,2460` | 静态确认Runtime renderer错误、promotion错误或mounted非空均Fatal；本轮真实plan无这些错误，没有追加伪造plan断言当作原核心故障证明。 |
| RE13 | §6 Snapshot/Invocation custody；`:4467–4558` | start成功或失败都Close control snapshot；Invocation Close失败压过先前provider/timeout，snapshot失败在收割Invocation之后仍Fatal。仅静态核对，本轮callbacks替代了整个call_block_once。 |
| RE14 | §6 原deadline与唯一cleanup grace；`:4563–4642` | 第一次expiry/epoch失效cancel同Invocation，只申请一次reap grace；第二次失败与不规范TakeResult终止。没有新provider请求或新的业务deadline。仅静态核对。 |
| RE15 | §6 cleanup不能恢复业务Success/重试；`:4636–4642` | 进入cleanup后即使取得late provider信封，也返回原transport deadline；调用者不会据QueueExhausted再发Write。本轮没有实际late Reply或Clock运行。 |
| RE16 | DEV-1 已发布请求不可撤回；`block-driver.rs:460–524` | dispatch前ensure/pre-revalidate失败withdraw_staged并Unavailable；mark_dispatched/publish后按completion收尾。完成后的revalidate错误仍有Unavailable分支。源码可见分支不等于有效Reply可达。 |
| RE17 | 原B20待证接缝；`buffer.rs:1010–1051`；`invocation.rs:2413–2442,3327–3337`；`ipc_core.rs:4278–4309` | Published observation来自固定binding；terminal-revoked不能Describe，Reply按原deadline/epoch和exact Invocation终态仲裁。尚无证据证明其他post-I/O复核错误能在仍有效调用中交付Unavailable，保持B20待证；没有做新的内核测试或不可达全证明。 |
| RE18 | Device §6.1 / RawStore §6 的零效果含义 | **确认P2合同歧义**：Device复核漂移的泛化Unavailable没有operation/phase限制，而RawStore恢复要求provider明确保证未发布Write效果。新项目只澄清既有文档，不把待证分支记成已证实实现缺陷，也不改编码或增加receipt。 |
| RE19 | 5.2/5.8 原完整consumer矩阵 | 实际ReceiptOnly plan补执行器证据；Put/Ref、crash cut、reply-loss、D90/D130整代回收和真正硬件Write/Flush矩阵沿原C4/C5证据，不从7项宿主观察推出完整出口。 |
| RE20 | 当前修复task与运行资格 | 下节5项实施收据可同步导航；host/ELF、已勾task不代表guest或ordinary producer就绪。本轮未重新执行这5项修复的构建/host gate，完整登录/shell/app-deps仍待原C5。 |

## 3. 修复状态同步

当前实施方已提交下列5项，任务数与evidence逐一核对；README 的早期导航据此同步，带日期的旧审计报告保留。下表是实施收据复核，不是本轮执行器harness的通过数，也不是 root 独立复跑。

| change / commit | 当前 tasks | 收据与边界 |
| --- | --- | --- |
| start-stack-binding-integrity / `bde20419` | 5 checked / 0 unchecked | 实施记录1004项kernel host、1项定向BootWired、RV64 lib及formal kernel-only build成功；完整guest和ordinary producer未验收。前次root的123项WIP复验仍属旧报告。 |
| layout-digest-contract-reconciliation / `2c702f07` | 3 / 0 | 两份基础ABI正文同步v6，strict/链接通过；没有更改Rust或重生工件。 |
| legacy-scheduler-idle-watchdog-eligibility / `dbde29f3` | 5 / 0 | 13项原模块/接缝host、RV64check及rlib通过；无实际idle-hook guest或formal多hart验收。 |
| legacy-assembler-request-borrow-lifetime / `1d1c7887` | 4 / 0 | 原请求改为局部owned Message，RV64 ELF成功；guest受独立boot HPA重叠阻塞，不代签formal launch/app-deps。 |
| legacy-vfs-request-borrow-lifetime / `02a313f7` | 4 / 0 | 原RECV请求按volatile字段形成owned Message，RV64 ELF成功；真实嵌套shutdown/late FS guest仍受独立boot HPA重叠阻塞。 |

归档期间另收到已提交的 DMA key 修复 `d030dd4e`：其4项 tasks 已勾完，收据记录1005项 kernel host与RV64 C4 ELF成功，未执行签名/QEMU或普通用户DMA。仅补同步该项导航与收据；没有把它纳入本轮执行器源码审查或重跑数。此补充发生在上述5项状态盘点之后，另记采集时序。

当前其他worker的实现、M1架构正文和C5交接文档不纳入本轮提交。主线HEAD推进与五项任务勾选不是对本轮冻结源码的整机重跑。

## 4. 输入、执行与保全

前4条命令保护93份输入/78份source与Cargo文件；其中所有产品源/Cargo字节等于冻结HEAD。Cargo dep-info确认57个实际local product source依赖均已在第一次编译前冻结，没有遗漏原模块。最终检查前另补 `invocation.rs` 的静态仲裁输入，形成94份/79份，同时冻结已生成harness lock；再次执行7项观察，以该最终命令作为完整lock保护证据。原9段摘录按冻结物理行逐段核SHA，与actual fixture中的唯一对应段完全相同。

6个原packaging tests被筛掉，shared/runtime-native crate的单元tests未作为此harness依赖运行，不能计为本轮原测试通过。最终与前期各25份case JSON分别保全；每个owned host image在解析和记录后删除，无共用fixture路径。成功Write实际写owned文件，成功Flush调用host `sync_all`；失败callback执行零文件I/O，不能模拟硬件partial Write或效果未知。原函数里的unsafe访问只指向审计拥有的4096-byte数组，未映射或解引用guest物理地址。

输入和原始命令/输出、harness/lock、9段摘录、25场景两次trace、实际test binary与dep-info、只读Luna定位/状态清单见[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/raw-store-executor-20261004/manifest.json)。状态清单和补充收据在测试之外收集，另记时序，不宣称全部受harness命令的输入保护。[核验脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/raw-store-executor-20261004/verify.py)只读归档字节，不执行其中程序。独占Cargo target在保全并校验相关artifact后清理，不删除其他worker缓存。
