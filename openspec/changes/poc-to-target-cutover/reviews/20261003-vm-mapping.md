# VM mapping / root / ASID 逐项审计（2026-10-03）

审计输入 HEAD：`631abfab4344ef54d3019cc9dc5b0442de788bf5`。按原 MM-1、tasks 2.3/2.4 与 D130 的 VM 机械部分核对；MM-2/PAGER-2 只核对有关调用边界，不代签 commitment、pager 或匿名 H4 全量验收。唯一 ActiveBatch 仍是 C5 设计门。

## 1. 结论与范围

确认两类 P2 内部完整性预检缺陷，已合并为同一限定 [OpenSpec 拓扑修正项](../../vm-local-table-topology-integrity/proposal.md)：同根本地 non-leaf table alias 未在整根 detach 前拒绝；跨 root 本地 table 共享未在 detach/free_root 前拒绝。三项隔离观察保全了当前行为，没有提交实现修复。

夹具先使用真实 VmCore 机制创建 root/ASID/PTE，再直接改写内核私有 non-leaf entry 构造错误拓扑。已核对的正常parent创建路径只分配新的pool页，普通参数不提交non-leaf PPN；本轮没有找到普通用户可构造该状态的证据，也没有为完整 production D130 构造相应 lifecycle/fault/resident claims。不能把机制缺口升级为已验证的用户可达越权或 C4 正常启动失败。

60 项既有 VM host tests 与三项独立当前行为观察均通过。host RFENCE 返回 true，counter 只观察调用/target；没有执行真实 RISC-V fence、HS ACK、SMP 竞争或新 QEMU。观察 tests 通过表示坏行为被复现，不表示修复或拓扑验收通过。

权威：[页表与物理内存所有权 §2.10.0–§2.10.3](../../../../docs/architecture/kernel/address-space-and-memory.md)、[D130](../../../../docs/decisions/D130-address-space-reclaim.md)、[M1 归属](../../../../docs/roadmap/milestones/m1.md)及 plan 的 MM-1。声明/消费者索引见[只读 inventory](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vm-mapping-20261003/vm-mapping-evidence-inventory.md)。Atlas scoped search/calls 返回的既存 structural cache 行号过期，incoming 仅当前 closure；关键结论均按物理源码核对，未把空/局部查询当全仓 absence。

## 2. task/spec 与实现逐项核对

| 条款 | 当前实现与判定 | 本轮证据边界 |
| --- | --- | --- |
| canonical、checked page range、W^X/空权限/write-only 拒绝 | range 检查 size/alignment、checked_add、Sv39 同半区；resident map/protect 均拒绝 W+X、空权限及 W 无 R。不为对齐的 2MiB 范围创建 huge leaf。 | `canonical_and_overflow_are_structured_errors`、`wx_is_rejected_on_map_and_protect`、`full_2mib_region_maps_as_512_4kib_leaves_without_huge_merge` 通过；不证明 MM huge-leaf split。 |
| TableRef generation 与页池退休 | page_index 同时检查 allocated 与 exact generation；alloc 推进 generation，MAX 槽不再 alloc，不回绕。resident GPA 不得别名本地页表池。 | stale/root-GPA/retired-slot/GPA-alias fixtures 通过；未执行真实 backing。 |
| 页表页、leaf attachment、ASID 三种容量独立 | prepare 先证明所需中间表和空 ledger slot；不由 physical resident ceiling 推导 alias/device PTE 容量。当前 c4-memory-import leaf ceiling 为4096，默认1024，未改预算。 | pool、sparse attachment、ASID exhaustion 与 C4 devices/aliases beyond resident capacity fixtures 通过；不是全代峰值测量。 |
| map reserve/bind/commit 的唯一槽与 V 发布点 | reserve 建可逆空路径、占 exact sparse slot，无 leaf PTE；bind 失败返回原线性 token；commit attachment Live 后才置 V、执行 exact shootdown，X 页另有 I-cache closure。 | prepared map、distinct reservations、wrong bind、capacity-before-backing fixtures 通过。 |
| abort 不遗失容量 owner | 短 reservation 释放槽并裁剪空路径；parent 被清时先 whole-root closure 后复用表。retained/resumed abort 只清短独占标志，explicit release 才归还原承诺。 | abort、retained failure/retry、anonymous closure preflight fixtures 通过；不代签 HS Anonymous op 事务或 H4。 |
| unmap prepare exact 身份且保持硬件 live | root/VA/PTE/ResidentPageId/slot 联合核对，attachment 暂置 Retiring；query仍可见，protect/第二次unmap拒绝；abort恢复，不需 shootdown。 | prepared-unmap abort/generation 与 protect identity fixtures 通过。 |
| unmap 批次只在最后 leaf 释放共享路径 | commit 重验 exact path/PTE/owner，清 leaf/空 parent、shootdown 后释放附件/storage；其它 Retiring/Reserved attachment 阻止提前 free table。 | batch-unmaps 与 last-unmap-prunes fixtures 通过；仅合法独立树，不能覆盖重复 non-leaf 路径。 |
| protect 只改权限，新增 X 才加 I-cache closure | exact owner/PTE prepare后置 Retiring，commit改权限→shootdown→必要fence.i→恢复Live；ordinary wrapper复用同一原语。 | roundtrip/W^X/protect/executable closure fixtures 通过；无真实执行取指。 |
| Device 与 Resident owner 不混用 | tagged owner；Device 恒 R、可选 W、NX，pager unmap/protect拒绝。lifecycle先整批 prepare/resolve，commit无Result；detach先核每页 owner/perms，VS closure后才到HS aperture终结。 | device NX/exact owner/abort/pool alias fixtures 通过；lifecycle/device composite时序静态核对，未新执行真实MMIO。 |
| 整根 detach 的 active/leaf/attachment 预检 | target active非零拒绝；固定 root/ASID/resident-hart 与 leaf digest，hidden reservation/device/corrupt attachment拒绝；commit首effect前重算。**本地table拓扑缺项见F1/F2**。 | empty/active/hidden/device/corrupt/supervisor fixtures通过；两项新detach观察明确暴露非leaf拓扑缺口。 |
| root free 先闭合 leaf，再清树与复用 | target树的有界visited queue拒绝内部alias/cycle、leaf和reserved；清PTE→target全量closure→free storage，ASID仍由owner随后release。**其它root引用未核对，见F2**。 | 原内部alias/cycle/free/deep-chain fixtures通过；新增跨root空树观察复现active peer table被free。 |
| ASID live不覆盖与复用闭包 | 稀疏绑定扫描候选避免碰撞；release要求root storage已free、active/resident均0；没有把切出当translation已关闭。 | wrap/exhaustion/duplicate-ASID/residency fixtures通过；不能弥补错误共享的non-leaf table。 |
| 调度 switch 与硬件/ledger 同一尾段 | lifecycle反查 exact old/target AS，Frozen只可作old；target必须Live且mutation lane空闲。VM目标先RFENCE/fence.i，再hardware callback，随后定长active/resident发布；same-ASID为无切换。 | VM prepared/direct switch/first activation fixtures通过；lifecycle接线静态核对，未宣称所有调度边。 |
| external supervisor branch 与本地 pool 分开 | seal只adopt一次，root写同一external slot；preflight重验live digest/exact entry，reserved range拒绝普通操作；whole-root遍历跳过external slot，不释放incarnation backing。 | supervisor adoption/drift/reserved-range/detach/free fixtures通过。合法external共享与F1/F2的本地table共享必须分开。 |

## 3. 已确认问题

### F1 — P2：同根本地 table alias 在 PTE effect 后才被识别

`vm.rs:2886` 的 `count_and_hash_detachable_root_leaves` 固定深度遍历每个 GVA 路径，没有把 non-leaf table index 作为唯一节点核对。将同一个合法 L0 table 的 entry 复制到同一个 L1 table 的另一个 slot 后，prepare 返回 `leaf_count=2`；真实 storage 中只有一个 resident leaf/attachment。

`commit_prepared_detach_resident_root:1240` 重算同样的count/hash仍通过。`:1287` retire清一次PTE，`:1288`的retired count断言以1≠2 panic，`:1292` shootdown尚未执行。观察同时证明两个alias VA的PTE查询均变None、attachment仍Retiring、storage未归还、resident_harts仍1。production panic是fail-stop，本轮没有观察到继续用户执行；问题是本应首effect前拒绝的坏拓扑被允许进入部分detach。

原 `aliased_or_cyclic_page_table_tree_cannot_partially_release_storage` 只验证 `free_root` 内部visited queue，不验证整根detach。该既有test通过不能作为F1已关闭的证据。

### F2 — P2：跨root本地 table共享未在detach/free前排除

当前拓扑检查只以target为边界。把peer的本地branch复制到inactive target，peer保持active_harts=1；target的detach prepare返回一个leaf和target_harts=0，commit正常返回detach fact，却把peer的PTE也清了，counter记录的closure target为0。不是普通ResidentPage的独立leaf共享：两个root指向的是同一non-leaf storage。

独立空子树观察复现 `free_root:1175` 的另一个结果：target内部只有一条路径，因此`:2694`的visited检查通过；free_root成功回收target root与共享child，peer root仍保存原entry、active_harts仍1。peer查询随后返回Corrupt，target closure依然为0。这证明target-only验证不足以证明“只释放本root本地storage”，未证明真实运行hart执行了陈旧translation或reuse利用。

两项统一按现有所有权契约立项。修正应在第一项effect以前验证目标table集没有内部重复且没有其它root引用，保持legal resident aliases与external seal分域；不得用扩大RFENCE target掩盖错误storage owner或增加另一张长期authority表。

## 4. 外层与未取得证据

Published D130的lifecycle会逐mapping/view/resident attachment正反扫描，安装三类reservation后再核对，最后比较VM leaf count；Unpublished detach也核对layout和resident set。因此直接VmCore观察不等于已构造完整生产输入。正常parent创建由`walk_or_create/child_or_create`分配新pool页，没有看到普通参数可提交non-leaf PPN的路径。read-only ResidentPage data alias、MMIO GPA、kernel supervisor data alias均不是本轮注入的本地table parent alias。

Device immediate unmap中的辅助Result检查出现在清PTE后，但其leaf_owner预检已验证同一ledger，外层prepared detach在独占lane先核全部页；未确认无腐化的当前路径会在中途产生可恢复失败。本轮未以Result语法位置或只读root/ASID观察器本身判定新缺陷。

本轮没有执行RFENCE错误注入、真实storage reuse后的访问、实际HS request/ACK、ordinary多Thread/SMP竞争或完整formal gate；不能据host counter代签这些门。Wait已确认问题与C5 durable Audit设计门仍保留原状态。

## 5. 执行证据与清理

三个Cargo命令均RC=0：baseline `vm::tests::` 60 passed/1031 filtered；隔离两项`review_observes_` 2 passed/1091 filtered；第三项exact free观察1 passed/1093 filtered。三项新test均只存在于隔离worktree的观察patch，主线Rust未改。统一host线程栈64MiB，不是guest kernel栈预算。

baseline stderr包含一个由supervisor drift fixture主动catch_unwind的panic；首个detach观察也主动捕获retired count panic。两条日志均逐字保留，不作为未捕获测试回归，也不把catch后继续查询的host行为解释为production继续运行。

完整命令、UTC、源码身份、两版63/87行的纯test patch和无损原日志见[Git证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vm-mapping-20261003/manifest.json)，由[证据核验器](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vm-mapping-20261003/verify-evidence.py)核对。所有独占Cargo target均已清理；清理前读数分别770800、755544、755828KiB，非峰值。隔离worktree按managed archive保留可恢复快照，原C4 fixture保持。OpenSpec strict/本地链接/范围检查另见[交付记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vm-mapping-20261003/delivery-checks.json)。

原stdout的EOF空行、unified patch的空行context marker及原MM-1摘录的末尾空行保持原始字节；diff格式检查仅精确排除这七个raw evidence文件，其余提案/报告/JSON/Python仍检查。没有strip观察patch或借全目录排除隐藏普通变更。

新项为PROPOSED，修复tasks尚未实施。本轮不宣布MM-1全量、全OS审计、C5 apply、登录/shell或`/app`/`/deps`完成。

## 后续修复记录（2026-10-05）

上述三项观察已由[本地页表拓扑修复](../../vm-local-table-topology-integrity/evidence/20261005-topology-fix.md)转为主线零效果拒绝回归。同一 `VmCore` 有界预检同时覆盖 detach 的 prepare/commit 重验与 `free_root`，并保留合法 ResidentPage leaf alias、external supervisor branch。默认/C4 VM host 测试、C4 D130 生命周期筛选测试与正式 RV64 ELF 构建/调用深度门已通过；未新运行 guest RFENCE/SMP，原审计时的现状与证据字节保持历史原貌。
