# mem — D122 Native runtime allocator core

本 crate 在同一个实现中替换了 mixed-class/global-list/in-band-header 原型。
权威契约见 [`memory-service.md` §2.19.4](../../docs/architecture/system-services/memory-service.md)，
实施状态见 [`plan.md` MEM-HEAP-1](../../openspec/changes/poc-to-target-cutover/plan.md)。
它只管理进程内 block，不拥有 SYSTEM MM commitment、kernel PTE 或 HiveBase backing。

## H2 当前实现

每个 32KiB `Page` 只服务一个 size class，按自身大小对齐。当前 profile 有 23 个
16..32768-byte class；更大请求占独立的连续、page-aligned range。large range 释放后，
可以把其中不同页用于更小的 range 或 class page，原 unsplit first-fit 已删除。
32KiB、class table 和每个 arena 最多128页都是内部 profile，不进入 ABI。当前单个
arena 上限4MiB（128页）；Assembler 与 MM 使用4MiB，Package 与 VFS 仍保留原2MiB（64页）配置。

`Heap::new` 接收已 commit 的 caller arena、独立的 `&mut [Page]` 控制存储、
`Owner { thread, epoch }` 和 cookie seed。构造时检查尺寸、对齐及控制区不与 arena 重叠，
控制存储原地初始化；core 不依赖 `alloc`，不在记录新 page 时递归分配。
该构造器目前用于 host/bootstrap backend，不会向 OS 建立或认证 mapping/commitment。

每个 descriptor 保存 class、owner、generation/cookie、allocation bitmap、remote pending
bitmap、requested 大小和 allocation/local-deferred/atomic-remote 三条 list 的根。
用户 block 前不再有 header。先做 checked arena range，再由 descriptor 判断页/slot
对齐、bitmap 和身份；通过这些检查后才读取 free block 中的编码 link。link 编码的是
页内 slot index，绑定 page cookie 与 slot，不把 payload bytes 解释成可直接解引用的地址。

每个 class 的 available/full/empty-retained 用有界 bitmap 表示。allocation 批量最多
初始化32个slot；一次 owner collection 最多收集32个remote entry。热路径选available
page，缺失时最多查看两个轮转的full candidate，再取empty/unassigned page；不遍历全heap
的block。full page上的remote publication不会直接改owner队列。H2调用者可显式对指定页
做有界collection；全heap并发唤醒/发现与owner退出协议仍须由H5闭合。

本地free进入local-deferred，allocation batch用完后才复用。remote free先进入pending并
用release/CAS发布；owner collection才减少requested/allocated账、更新队列。当前这条
路径通过`&mut Heap`串行执行，用于验证三list状态转换；没有并发frontend、Thread exit
takeover或跨hart竞争证明。large remote free当前拒绝，不把小页测试外推到H5。

空页换class/range时generation递增，cookie绑定页、owner及不可变布局字段。large分配先
核全部页的empty bitmap、旧descriptor及generation，再修改任何页；large释放先核全部
tail。坏identity、generation耗尽、坏tail不得留下半个range。没有新增HeapHandle。

## 安全与证据边界

foreign/interior、未分配slot和immediate double free会拒绝；伪造旧header无效。
独立metadata避免用户block的header覆盖决定allocation身份，但不是对进程内任意写入的
完整防护。cookie/link encoding只是检测机制，不是MAC或secret authority；没有硬件tag时，
不能识别地址已经重用后的通用stale-pointer ABA。

H3/H4已有 `runtime-native::heap` 经现有 MM Endpoint 的串行慢路径。受限 C4 Package root
已将同一 `NativeHeap` 用作 [`GlobalAlloc`](../system-services/src/bin/package.rs)，保留
catalog 至 D90；assembler root 用它暂存 preparation，并在 Ready 前完成 exact dealloc、
Decommit 与 Release（见[assembler consumer](../system-services/src/bin/assembler.rs)）。它们依赖 C4 对应 root
grant/guard，原 C4 出口另有受限启动与故障回收验收；这不等于普通程序 admission、完整 H3/H4
跨层矩阵或硬件回收全部闭合。H5 多 Thread/owner exit 与 H6 安全 seed、随机 reuse、quarantine、
guard、pressure policy 和跨 scope scrub仍未完成。caller-arena constructor 仍只用于 host/bootstrap，
不能代替正式 Package heap。

`Stats`记录current requested/实际allocated payload、各自peak及live block数量；remote
pending在owner收集前仍计入。small capacity按class计，large按独立range计，不含控制存储。这些不是MM的
committed/resident/extent账。控制区在正式消费者中由 wired/static BSS 持有，须纳入原预算；
host `size_of` 只描述当前宿主布局，不代签 RV64 ELF 或完整 Native 调用深度门。

## 验证与消费者

`cargo test -p mem --release -- --nocapture`覆盖range/bitmap/link损坏、三list与owner epoch、
完整64页mask、large原子预检与page重用。固定2000-step命令序列分别在4页和32页arena中
核对独立requested/capacity shadow、payload与不重叠，报告OOM和host alloc/free
p50/p99/p999。时延不设机器相关阈值，也不代签Native调用深度或实际MM运行。

原64KiB profile 的同一32页命令序列下，旧1KiB large阈值有45次OOM、最大瞬时内部浪费比例95.86%；延伸class
到32KiB后为0次OOM、27.08%。4页arena仍频繁耗尽，不能以调class表代替容量预算。
H1历史基线与H2日志、实际构建口径见OpenSpec review §219–220。

legacy `sos-services::bump` 保留原1MiB+128KiB可用arena（当前36页），另配独立静态metadata和显式对齐余量，
只用于原串行bootstrap身份与固定seed。受限 C4 Package 与 assembler 是实际 NativeHeap
consumers；其单 Thread/runtime-local owner 与确定 seed 不代表 kernel Thread identity 或 H6
安全随机种子。ramfs仍保留8KiB文件内容区，已改用原inode offset/length寻找空闲span，
不使用 Native block heap。

## H3/H4 backing 转换（review §255）

`Heap::new_reserved` 只初始化独立控制页，arena 从零 committed 开始。原 Heap 增加一个
commitment bitmap、一个 pending selector 和不回绕的 backing epoch，没有第二个 allocator
或物理账本。selector 绑定 base、owner、seed、epoch、range/action；同址重建的 unsafe
构造契约要求新的 seed，不能把旧实例的 MM 结果用于新实例。控制页可以复用，构造时完整清空。

`prepare_decommit` 整段核对空页、remote/pending bitmap，再从可分配队列摘除。未知结果下
保留旧 metadata 和 committed 观察，alloc/free/collect 都不能访问被隔离页。只有 exact
MM terminal 才能 unsafe finish 或 abort；finish 不读已丢弃 payload，重承诺后不会沿旧 link
分配。`prepare_allocation_commit` 只提交可满足目标 allocation 的连续 span 中尚未承诺的 run。
remote publication 必须先由原最多32项 collection 排空；不隐式扫描全 heap，也无 purge timer。

`committed_bytes` 是本地已确认的 backing 观察：未知 Commit 可能已经被 MM 收费，未知
Decommit 仍保留旧观察，均不能据此作系统退款。MM/kernel/HS 继续拥有原 quota/resident/extent
账。`can_release` 要求没有 pending、commitment、live block、队列项及非空 descriptor。

原64KiB profile 的 host `size_of` 为 Page9304、Heap912、NativeHeap1136、AnonymousMemory176 bytes；Package
与 assembler 的 Page 数组放在 wired/static control 中，不在 slow path 栈上生成。5872-byte
RV64 heap 编译探针是历史编译证据，本轮未复验，不与 host 大小混用，也不代签当前完整
consumer 调用深度。原 C4 Package grant/十一根 guard 的证据见[出口记录](../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)；NATIVE-STACK-1 与普通程序启动门仍按各自任务验收。
