# 保留 VFS 私有 IPC 与关机借用审计（2026-10-04）

基线 `e9195c9a4d7676cd87ee49600effd5975ab81c9d`，VFS 源码与已提交5942baea一致。按原 FS-1/FS-VFS、PM/D43 保留协议与 C5 E2/I2、C6 J3/C7 K1 核对18项。**确认一项限定P2：FS处理函数的共享消息引用跨嵌套shutdown存活，同一RECV又被借为可变引用。**已独立立[legacy-vfs-request-borrow-lifetime](../../legacy-vfs-request-borrow-lifetime/proposal.md)，四项未实施任务；没有改产品源码、原任务/架构正文，未回填成RamFs实例修复失败。

## 输入与判断层级

冻结35项输入：4份完整物理源码（VFS、PM、sos-services lib、shared lib）均与HEAD相同，31份合同/历史报告中18份为其他聊天的未跟踪设计文件。它们是选定静态接缝的输入，不是全仓调用、编译或OpenSpec解析器依赖闭包。Luna清单逐点核对原接收/关机调用及对应合同，Root以物理源码作结论；Atlas旧索引行号与物理文件有差异，focus incoming只作定位。

本轮没有新增Rust fixture，没有编译、原Rust tests、Miri、无效引用执行或QEMU。七条成功OpenSpec strict校验的真实命令/RC和所选输入前后SHA见[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vfs-private-ipc-20261004/manifest.json)；strict只证明当前提案格式，不能证明修复或运行正确。前轮/实施方的20项kernel与23项fs tests、RV64 check均不累计到本轮。

## 最短因果链

物理源 `service_vfs.rs` 的最短链如下；不要求回调重新进入任何文件系统后端：

1. `rust_main:981/993` 从RECV取得 `&mut Message`，把同一对象以 `&Message` 传入 `handle_fs:1113`。
2. `handle_fs:1121` 调用 `pm_cap_query`。它正常从另一个REPLY接收并按值复制，但在收到 `sender==PM_PID && CMD_SHUTDOWN` 时于565–566行进入不返回的shutdown路径。
3. `shutdown_flow:1019` 调用 `wait_exit_approval`，1069行再次调用 `recv_msg_mut`；该helper在442行从同一个RECV UnsafeCell重新形成 `&mut Message`。外层 `handle_fs` 调用尚未结束。
4. `Message` 的完整字段是两项u32与32-byte payload，没有内部UnsafeCell。其共享引用不允许独立重新借用/写入同一Message。拒绝late FS回调只防止backend重入，没有关闭这条消息别名链。

这是按源码与当前语言合同推出的借用违规条件，不声称已在正常用户输入中触发或观测guest UB。[Rust Reference](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedalias)保留精确模型的未定部分，同时规定引用参数在调用期间的存活下界；[UnsafeCell文档](https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html#aliasing-rules)明确从cell取得普通引用后仍需履行该引用的别名义务。外层cell、volatile、单hart、函数最终不返回，均不能成为当前重借用的依据。

## 逐项核对

表中svc为冻结 `crates/sos-services/src/bin/service_vfs.rs`；不是Atlas缓存行号。

| ID | task/spec与真实接缝 | 判定与范围 |
|---|---|---|
| VP01 | FS-1/FS-VFS 当前服务身份 | 旧VFS使用Message/PID、lorefs `/`/tmp/disk，仍是保留服务；BP3明确它不是目标normal VFS consumer。不能用其GO/实例构造代签七根或普通/app/deps。 |
| VP02 | 5942实例修复交界；svc:976–993 | 一次RamFs::new后沿主循环传借用，退出等待没有再次取得RamFs。公开global/registry问题已按原项修复；本轮只静态核对，不重跑其23项fs/RV64收据。 |
| VP03 | 原消息真实owner；svc:111–120/435–442 | RECV与REPLY各是UnsafeCell<Message>；private无参helper返回static mut，单hart注释不能证明嵌套借用唯一。此次finding只在已定位的RECV因果链成立，不泛称全部global均已观测违规。 |
| VP04 | 普通provider往返；svc:445–463 | recv_reply使用REPLY，再逐字段volatile复制为局部Message；正常cap/store/blk回包不会因这条helper覆写RECV。按当前单个pending等待解释，不假称拥有formal operation/generation correlation。 |
| VP05 | 原FS请求跨cap等待；svc:1113–1148 | handle_fs的共享Message参数覆盖cap query调用，等待后仍解析payload。其参数受外层调用寿命约束；当前请求不是owned snapshot。P2链无需进入lore/FAT。 |
| VP06 | PM控制消息先验；svc:565–566 | cap等待先匹配PM+query回包，再识别PM+shutdown；后者进入退出协议。源码明确支持该接收条件；本轮未执行该时序的guest验证。 |
| VP07 | 三种pending等待；svc:478/566/893 | store、cap、blk均识别PM sender与shutdown，并调同一不返回路径。三个callback route同归一次接收借用修正，不立三套项目/协议。 |
| VP08 | 四个shutdown caller/三个RECV取得点 | Luna与物理源码核得GO964、请求981、退出1069，以及store478/cap566/blk893/main994。主循环直接shutdown路径没有handle_fs共享参数，不把它等同本P2最短见证。 |
| VP09 | shutdown进入与原PM协议；svc:1007–1019 | 局部EXIT_REQUEST发往PM后进入批准等待；函数不返回，不是已返回到main并释放请求调用。不能以process_exit为更早alias closure；是否实际完成PM往返另待guest。 |
| VP10 | 批准等待；svc:1067–1095 | 新取得的消息指向RECV并传给原ipc_recv；重新形成引用就与外层共享参数冲突，无需执行任何新FS命令。这是新P2所需的完整局部源链。 |
| VP11 | late FS与纯metadata；svc:1084–1088/1101 | 八类FS命令返回ERR_STORE，MOUNTS只答不可变描述，没有backend操作；该5942行为符合原停止新FS工作说明。它关闭backend重入，不关闭RECV引用重叠。 |
| VP12 | reply关联；svc:521–541/1188 | 正常reply从RECV读sender，own_pid从它读recver；普通REPLY往返不改它。shutdown不返回后late reply对应最新退出等待消息，不声称随后给原请求错发回复。修正快照须保留这些关联。 |
| VP13 | private lore/FAT与请求owner；svc:647–655/905–939 | 保留私有backend仍用static状态；此次只核callback是否重新调用backend，未执行alias/concurrent FAT或另确认其全部生命周期安全。原global项目明确排除这些；不能因单个P2扩成全服务重构。 |
| VP14 | in-flight store与scratch；svc:178–203/387–404 | with_store_io只在f返回后恢复scratch；pending wait若进入不返回shutdown就没有此返回路径。源码不提供新的drain/abort/durable receipt。本轮未观测provider写effect、损坏或死锁，不把未完成结果改写成无effect或确认第二缺陷。 |
| VP15 | PM批准和死亡事实；pm:2118–2275 | 原协议dereg→依赖撤出→reclaim→watch clear→批准→service exit；其存在不让仍执行的Rust调用先返回，也不是D90正式不可失败回收barrier。这里静态核对保留路径，不代签teardown完成。 |
| VP16 | 原Rust调用/内核机制分域 | sos-services lib:1477接收裸指针的旧ecall，1545退出不返回；shared lib:357的Message是Copy定长值。合法映射/内核写入权限不证明借用有效。正式Native raw trap项目已有独立范围，不合并为旧IPC兼容API。 |
| VP17 | C5 E2/I2正式替代 | E2仍需exact FileId/grant/durable Head及普通VFS消费；I2要求必要in-flight收尾、真实flush与owner停止序。旧“立即请求批准”不能填这些门；本P2局部修正也不新增这些承诺。 |
| VP18 | C6 J3/C7 K1与最小修正 | 新项只在处理前取得原Message值、结束静态借用，保持现有回复/授权/late FS拒绝。旧Message/PID仍按J3映射实际替代、K1退役；本报告不是已完成删除manifest，不新增运行时桥、消息池或状态authority。 |

## 项目与验证出口

新项与 [filesystem-instance-state-ownership](../../filesystem-instance-state-ownership/proposal.md) 和 [native-trap-rust-safety-boundary](../../native-trap-rust-safety-boundary/proposal.md) 分开：前者持RamFs公开状态，后者持正式raw trap客户端的对象义务，当前问题是保留VFS内的消息参数与嵌套回调。现有C7最终删除不能把当前修复写成已实施；也不为了短期保留建立长期旧服务接口。

实施应从同一次接收产生owned Message，在进入所有可嵌套处理前结束对static槽的借用。复核三个接收点、四条控制路由、sender/recver/payload与late FS行为，并构建真实RV64 consumer。若旧[boot HPA项目](../../legacy-boot-image-hpa-overlap/proposal.md)仍阻塞guest，记录实际限制；不执行旧非法引用来“证明”P2，不用host编译代签guest。正式in-flight close、持久根选择和/app/deps仍沿E2/I2原验收。

## 证据与交付

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vfs-private-ipc-20261004/manifest.json)索引35项冻结输入、物理行见证、Luna清单、七条strict原日志、guard与只读verifier。首次宽输出被截断后进行了有界重读；两次猜测独立syscall/vfs_protocol文件不存在，随后定位同一sos-services lib的真实模块。prepare中git show对18项未跟踪设计报缺路径属预期分类。新提案首次strict因缺`.openspec.yaml`中的skip_specs元数据退出1，已保留原stderr及最初3份文档；新增正确元数据后仅复验该项退出0，合计8次尝试/7次成功。初轮守护35份原输入+3份提案，重验守护原输入+4份提案/元数据，期间均无漂移。未重新执行已通过的六条命令。原数据未改写。

本轮只提交新提案/设计/四项未实施任务、审计报告/证据和本聊天导航。文件系统实例行按5942的原实施收据更新；其他聊天的IPC/架构草稿、原C5/C6/C7任务与实现源码不归本提交。本轮无Cargo编译缓存新增或清理。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/vfs-private-ipc-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/vfs-private-ipc-20261004/verify.py --current
```

只读校验归档，current另报当前漂移；整体OS审计继续。

## 后续修复追踪（2026-10-04）

上文同槽借用结论是修复前历史状态。独立 [legacy-vfs-request-borrow-lifetime](../../legacy-vfs-request-borrow-lifetime/proposal.md) 已让主循环在处理前按原字段级 volatile 纪律取得完整 owned `Message`；cap/store/blk 等待中的 shutdown 不再重借用外层请求对象。其[执行证据](../../legacy-vfs-request-borrow-lifetime/evidence.md)记录 RV64 service-vfs ELF 构建及 guest 未验收边界。RamFs 实例状态、backend/I/O 与正式停止协议仍属各自项目。
