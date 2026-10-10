# 保留服务私有 IPC 请求借用审计（2026-10-04）

基线 `f70144d9cc3cc5b9e234415f5eaa6455c7d45883`。按原 task J/D48、D43 retained 行为及当前 C5 F3–F5/C7 K1 核对20项。**新增一项限定 P2：assembler launch 的共享请求参数与普通 checkout 回复的同槽独占重借用冲突。**已立 [legacy-assembler-request-borrow-lifetime](../../legacy-assembler-request-borrow-lifetime/proposal.md)，四项任务未实施。VFS 的 shutdown 借用仍归原项目，store/blk 的独立回复槽不能判为同一问题。本轮没有改产品源码、原任务或架构正文。

## 输入与判断层级

冻结45项：16份完整物理源码（14个 retained bin 与 sos-services/shared lib）及29份 task/spec/历史报告。源码除 service_net 的既有未提交 DMA 修正外均与 HEAD 相同；assembler SHA256 为 `33b10d0a7aba43b8e7615149e182e73b5fee5ff48fbd897ee8eee596501cb812`。设计草稿按实际工作字节记录，不把其已勾的 design handoff 写成 runtime 已实施。这是选定 IPC 接缝，不是全仓、编译或 OpenSpec 解析器依赖闭包。

Luna仅做13个 bin 的行号/缓冲清单，Root核真实函数体与调用。初清单错误地把 pub extern rust_main 中接收归到此前 stats/channel_name，已要求纠正函数范围后保留最终原清单及核对记录。Atlas返回旧行号与同名函数误连、35节点截断，不能作为全调用覆盖或当前物理行证据。早期宽 locator 输出有截断、一次猜测独立 syscall.rs 不存在、一次空 specs glob 被 zsh 拒绝；随后定位 syscall 位于 lib、specs 按项目规则刻意为空，结论使用冻结完整物理源。

本轮六条 OpenSpec strict 真实命令均 RC0，每次前后49份原输入+新提案字节稳定；随后本聊天导航插入使 frozen plan 单项改变，current verifier 单独分类该精确导航差异。**零 Rust 构建、零原 Rust tests、零 Miri、零 QEMU、零无效引用执行。**没有为静态 finding 运行旧 UB；strict 只验证项目格式，不证明修正或 guest 行为。本轮没有新增 Cargo 缓存。

## 最短因果链

1. `service_assembler.rs:374/375` 从 RECV 取得 `&mut Message`并接收；404行识别 PM+CMD_LAUNCH，406行将它共享重借用给 `handle_launch:539`。
2. 545行起提前复制 sender、which、hpa、size，合法 which 与 map 成功后发送 store checkout；send 成功时625行调用 `recv_reply`，此时 handler 调用尚未返回。
3. `recv_reply:1360` 独立从原 RECV UnsafeCell 取得 `&mut Message`，1361行传给 ipc_recv。原共享参数仍指向这一 Message；返回值最终是 owned Message，不能倒推之前重借用已合法。
4. shared 的 Message 为两个u32与32-byte payload，内部没有 UnsafeCell。原消息的提前字段快照与外层 cell 均不关闭这个参数引用边界。

按当前 [Rust Reference](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedalias) 与 [UnsafeCell 文档](https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html#aliasing-rules) 推论：引用参数具有调用期间的存活下界；从 cell 取得普通引用后仍需遵守其别名义务。精确模型的未定部分不能作为此独立重借用的依据。单 hart、volatile 和最后一次显式读取都没有让尚未返回的函数调用结束。

这条 finding 不依赖 shutdown 或后端重入。源码540–544行关于曾经回复给 store/卡死的注释是历史说明，不是本轮运行证据；本轮也不声称已触发 UB、损坏、错发或死锁。P2修正限定为处理前形成原 Message owned 请求，结束对 RECV 的外层借用。

## 逐项 task/spec 核对

表中行号均为冻结物理源；A=service_assembler，S=service_store，B=service_blk，P=service_pm。

| ID | task/spec 与实际接缝 | 判定与范围 |
|---|---|---|
| RP01 | task J/D48，ADR index 的 D48→D66/D76 | retained store→memory→flat process_create 解释历史装载机制；不等于目标 ActionHandle/PackageInstance/PM create。源码注释与正常场景不代签正式应用。 |
| RP02 | A:166/169/374–406，PM+CMD_LAUNCH gate | RECV 是唯一请求/回复接收槽；唯一 handle_launch caller 在共用 cascade。handler 指向静态槽，尚未取得完整 owned 请求。 |
| RP03 | A:539/625/1360–1361，Rust 参数边界 | handler 未返回时独立形成同对象 &mut，确认新增 P2。结论按完整物理调用链及语言合同，不依赖 Atlas 旧索引或客体时序复现。 |
| RP04 | A:540–561，原 sender/字段提前快照 | 原改动避免后续 msg.sender 读取 store 回包；这是语义字段保持，不能缩短整个共享参数的调用保护。不能仅再复制 sender 或改注释宣称修复。 |
| RP05 | A:563–677，which→map→checkout→create | 三种 revision、expect_len、map失败、send失败以及正常 unmap/create/reply 已核。进入嵌套接收需要合法which/map/send；拒绝前返回分支不作为同槽重借用见证。新项须保持顺序与回复目标。 |
| RP06 | A:1359–1371，recv_reply 返回 Message | helper 最终按值返回，不能补救取得引用的较早冲突。other顺序 helper 的调用没有本次已确认的 Message参数，不因同槽复用就扩大到所有 helper。 |
| RP07 | A:282/301/372/433–449，VERIFY/NORMAL/cascade | 两种模式共用 cascade；退出批准的接收在 launch返回后或withdraw分支后，未发现第二个共享请求参数 witness。新项核四处接收，不添加第二套loop。 |
| RP08 | S:208–217/555–616/852–938，cap/map嵌套等待 | handler请求指RECV，recv_reply指独立REPLY并返回值；cap查询后仍读请求payload是当前独立槽支持的行为。不能借 assembler finding 报 store同槽覆盖。 |
| RP09 | S:272–304/366–398/827–848，D43/done | handle_done仅同步reply/stats/bye，没有嵌套recv；main shutdown不传消息参数。repo通过已有参数合法子重借用给late handler，与从raw global独立重借用消息不是一回事。本轮不代签raw backend生命周期。 |
| RP10 | B:65/68/100/178/522–608，D50 | 请求0x40404100、回复0x40404128，差40字节等于原Message大小，不相交。mm_map→recv_reply取得reply槽；退出wait无外层&Message参数。DMA/驱动state已按原独立项目核，不重复累计。 |
| RP11 | service_mm:96/102/110/158/201–455，D33/D43 | 消息handler内只做字段解析、map/unmap与独立REPLY发送，没有嵌套接收；shutdown在main分支调用无Message参数wait。未发现当前同类链，不宣称全部unsafe/global/thread安全。 |
| RP12 | service_ipc_reg:94/100/108/192/236/278/314–645，D42/D43 | handlers同步登记/查找/注销并发独立reply；e2b/finalshutdown/exit等待由loop控制分支进入，不传Message参数且外层本地引用已最后使用。不能把每个顶层循环复用槽判成受保护参数重叠。 |
| RP13 | P:596–637/6108–6125，D43/Task J | next_msg/recv_msg返回Message值，main借用局部msg传给run/exec/create；handler嵌套recv写静态RECV，不写外层局部值。此owned dispatch是已有最小结构，不需要新消息owner。 |
| RP14 | P:4570/5066/5654/5975/6131/6170/6204，pending合同 | 各wait返回Message值；predicate借用局部值，stash/front复制到pending。这里只核请求对象与槽不同，不给有限pending、sender关联、raw trap或未知结果策略补运行验收。 |
| RP15 | service_shell:1835–1852/1924，原J/FS-1 reply读取 | wait_reply逐字段volatile形成owned Message；外部调用者消费返回值，exit_cmd无Message参数。argv/publicRawVaMem已有独立审计项，本轮不重复计为新finding。 |
| RP16 | client_store:426–438、client_test:80/103、net_test:318–359 | client_store返回Message值；client_test在原局部循环接收；net_test reply getter与外层控制loop分开，未发现借用请求handler再接同槽。清单是这三个consumer的检查，不扩大到全应用soundness。 |
| RP17 | service_net:274/301/350/389–591/627–690，NET retained | handler内无嵌套ipc_recv；reply在独立REPLY，shutdown在main无Message参数wait。冻结的是既有DMA未提交字节，不重新累计前轮2原tests/RV64收据，不关闭反向首次切换task1.4。 |
| RP18 | service_exec:55–100、service_hello:64，D46/D43 | exec复用本地Message，各接收前相关字段消费已结束；hello仅批准loop，均无受保护Message参数的嵌套接收链。不代签WASM、全局linear memory或完整退出协议。 |
| RP19 | 原VFS项目/报告，VFS:442/566/981/993/1069/1113 | 原P2条件仍在：handler cap等待遇shutdown后重借RECV；普通provider往返用REPLY。该四任务仍待实施，此处只作控制对照，不重复立项或回填成fs实例修正失败。 |
| RP20 | C5 F3/F4/F5、C7 K1/K2/K3，当前task/design | C5 handoff三勾只为设计交接，implementation-plan明示runtime NOT IMPLEMENTED。single/multi member、exact/app/deps、真实依赖版本结果仍需原ordinary consumer运行；C7删除Message/PID/flat在C6后，不能用未来删除豁免当前consumer引用义务。 |

## 修正出口与证据

新项目只让原请求在 handler 前成为 owned 值/局部快照，保留当前 PM gate、sender/recver/payload、which/revision、错误回复及启动顺序。原 Message 已 Copy，不需要新池、registry、transport、状态服务或 formal bridge。必要消费回归与真实配置 RV64 service-assembler build由实施项交付；合法 guest retained launch可运行时再验。旧 [boot HPA 重叠](../../legacy-boot-image-hpa-overlap/proposal.md)仍独立保留，不能绕过它后用guest失败补本finding，也不能用本项关闭C5/app-deps。

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/retained-private-ipc-20261004/manifest.json)索引冻结原输入、提案、物理行见证、纠正后的Luna清单、Atlas定位限制、六条strict日志、前后guard与只读verifier。source/task/design保持原字节；只有本聊天新增项目、报告和精确导航进入提交，其他聊天的dirty正文/任务保留。无Cargo构建缓存新增或清理。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/retained-private-ipc-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/retained-private-ipc-20261004/verify.py --current
```

只读校验归档不运行OS代码；整体OS审计继续。

## 后续修复追踪（2026-10-04）

上文 RP01–RP05 的同槽借用结论是修复前历史状态。独立 [legacy-assembler-request-borrow-lifetime](../../legacy-assembler-request-borrow-lifetime/proposal.md) 已在共用主循环成功接收后形成完整 owned `Message`，并让 launch handler 借用局部值；嵌套 store 回包不再重借用外层请求对象。其[执行证据](../../legacy-assembler-request-borrow-lifetime/evidence.md)记录实际 RV64 service-assembler ELF 构建及 guest 未验收边界。VFS 借用和其它 retained/formal 项仍独立。
