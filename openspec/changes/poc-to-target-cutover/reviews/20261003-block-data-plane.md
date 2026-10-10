# 2026-10-03 Block 数据面逐项审计

源码基线 `057bf1d2149ccce3d5472fa88470de348f430389`。按 DEV-1、tasks 2.1/2.2/2.3/2.4/2.8/5.2/5.8、Device §2.1/§6.1、D123/D124 与 RawStore §6 核对24项。确认 **VU block 的 `avail.idx`→MMIO QueueNotify 缺少硬件顺序**，独立立项 [`block-dma-mmio-ordering-integrity`](../../block-dma-mmio-ordering-integrity/proposal.md)，PROPOSED、未实施。post-I/O Buffer 复核疑点仍有正式可达性缺口，记录在 B20，不混入修屏障项目。

8组既有主机命令共34项通过：27项主范围、7项跨层 helper。初始 inventory 只有33项声明，第8组过滤器额外选中1项 formal runtime continuation helper；原 inventory 与差异记录都保留。简化 RV64 compiler-lowering 编译 RC0，不算测试，不是正式 ScriptOS block ELF。没有改主线 Rust、测试、ABI、预算、锁文件、权威正文或原 task 勾选，没有运行签名/QEMU 或普通应用。专属 Cargo 缓存926064KiB已清理。

| ID | task/spec 不变量 | 实现证据与限制 |
|---|---|---|
| B01 | DEV-1 与 C5 普通运行完成门独立 | DEV-1 仍 ACTIVE，当前 C5 DESIGN GATE/APPLY NOT OPEN。既有 C4 启动验收不等于正式 login、shell、普通 `/app`/`/deps`；本轮只核对 Block。 |
| B02 | 共享机制不能取得物理或 Buffer 权威 | `virtio-block-core` 管 checked geometry/descriptor/completion shape，`virtio-mmio-core` 管现代 register步骤；authority adapter 持有 mapping、DMA backing、epoch、journal。两个 core 不保存 capability 或 request owner。 |
| B03 | Block caller 来自 kernel origin 和闭合资源规则 | bin `serve:358` 在 adapter 前核对 well-formed BootRoot/BootServiceSet/raw-store role；adapter 自身注释明确只验 shape，不代签认证。C5 普通 client 尚未从此门上线。 |
| B04 | Read/Write 是一枚精确 Borrow Buffer，Flush/Describe 是零 shape | shared SOSBLOCK codec 与 kernel received/reply gate分工；caller不能声明GVA、custody、长度、queue id或DMA address。5项codec通过；typed TrapCall helper仅验证编码，未执行实际trap。 |
| B05 | D123 protected prefix 永远不成为普通 LBA | bin `block_main:269` 比较 namespace/config block size，再用真实capacity减sealed起点；`request_plan:942` checked加起点后由core再验physical end。shared `DeviceBlockNamespaceObservation:534`没有disk自报范围。此处静态核对，不重验完整manifest/DTB。 |
| B06 | MMIO 与 DMA 来自 exact MM/Device 联合事实 | bin从MM获取layout reservation及2页private DMA，核对实际GVA/长度再Bind；CPU地址与device DMA地址分开。core placement检查disjoint/overflow。DMA key全代约束已由上一轮独立项目覆盖，不重复立项。 |
| B07 | 现代 features/config/capacity 稳定后才 Ready | modern-only reset/activate；core `read_stable_block_config:556` 用config generation前后匹配并checked capacity sectors×512，block size限512–4096幂次。bin比较namespace geometry后建queue再Ready。core/mock通过不证明实际MMIO顺序，见B13。 |
| B08 | LBA、乘法、offset、custody 在 credit effect 前验证 | `BlockQueue::submit:372`先validate；adapter先预留不可见transfer，queue拒绝恢复同一generation。既有invalid范围/custody、credit满、rollback测试通过，没有改变N=1 production ceiling。 |
| B09 | Invocation、Buffer 与原 deadline 精确相关 | adapter绑定call slot/generation/audit epoch/sequence、local Buffer raw、完整request与第一次观察；拒绝同call/同Buffer live关联。`revalidation_target:832`返回原handle/deadline，wire不能覆盖相关事实。 |
| B10 | Staged 可以撤回，Dispatched 不能当零效果 | `execute:460` preflight/首次复核失败调用`withdraw_staged`；`:498` mark_dispatched后才publish。queue的Staged withdraw与reset测试通过，不能由Completed/Dispatched撤回伪造无效果。 |
| B11 | client Buffer 与 device bounce 分离 | Write先把RO borrowed caller bytes复制到private bounce；Read仅在success与fresh exact RW观察后复制到caller。设备descriptor只指绑定DMA区，client mapping没有BindDma；本轮没有普通用户/no-IOMMU硬件consumer验证。 |
| B12 | Read/Write三段，Flush两段，无零长伪装 | `prepare_request:538`使用core descriptor plan和device DMA base+固定offset；Flush header→status，无data。checked byte/sector/地址、direct head=0与flags由8项block core/mock测试覆盖，producer owner仍在bin。 |
| B13 | descriptor/entry→idx→MMIO notification 必须有适当屏障 | **确认缺口。** bin `publish_request:571`只有idx之前的Release；idx写后经core notify直接到`:725` volatile MMIO store。没有隐藏I/O fence。简化RV64 lowering生成`sh; fence rw,w; sh; sw`，不足以建立普通内存写→I/O写。已立独立项目；未观测真实硬件乱序或QEMU故障。 |
| B14 | used.idx、head、length、status 必须共同匹配 | bin `wait_for_completion:580`只接受last+1，之后Acquire再读used element/status；core `validate_completion:341`要求head exact、success长度Read=data+1/Write或Flush=1，已知错误只在非零有界len返回DeviceError。malformed路径reset，不伪造success。 |
| B15 | device ISR closure 先于 kernel IRQ Ack | bin清已知ISR bits、复核zero，再按实际DeviceWait sequence调用DeviceAck；未知bit失败关闭，same used idx只继续等待。共享mock验证寄存器步骤，实际MMIO ordering仍依赖B13项目核对；本轮不重跑HS claim/delivery。 |
| B16 | hardware reset 后才产生 reset-only outcome | `reset_active_transport:654`先reset现代device并查QueueReady=0，随后queue reset/reactivate。Staged与Read→Cancelled，已Dispatched Write/Flush→CompletionUnknown；queue拒绝driver直接伪造这些outcome。10项queue/adapter测试覆盖机制，无新guest reset。 |
| B17 | epoch 与slot generation 防止旧completion复活 | reset先checked epoch+1；queue complete要求当前epoch与exact ticket，take允许收集reset生成的原ticket terminal，再回收generation。slot MAX退休，不能wrap复活；不把旧ticket收集误判为旧设备completion接受。 |
| B18 | reset 后真实config漂移不得继续 | `reactivate_after_reset:676`清queue/DMA并重新activate，返回configuration必须全等原值，再归零avail/used idx。原device_sequence仍来自kernel Wait observation，不自报新lease。静态门，不代表C6多设备资源矩阵完成。 |
| B19 | 每次复核比较固定baseline，不用fresh值覆盖 | adapter `revalidate:847`逐字段核对原GVA/length/access以及完整request关联；观察漂移与slot ABA测试通过。纯host观察拒绝不证明生产中能合法制造漂移或终止后成功Reply。 |
| B20 | 已有Write效果不能以零效果普通失败恢复RawStore | bin`:516`在Success/DeviceError后复核失败会置Unavailable，RawStore `write_runtime_page:3279`在尚无已知write_effect时把Unavailable作为普通恢复。**待证。** Buffer `describe_local_bulk_window:1010`只返回固定Published binding；deadline失效由Invocation `prepare_reply:2413`重新仲裁为transport deadline，cancel/终止也不能再成功回复。尚未证明别的复核错误能在仍有效Invocation中成功提交Unavailable；不能仅凭分支断言真实RawStore恢复。后续新consumer/寿命规则变化应复核，当前不立实现修复项。 |
| B21 | Reply终态归IPC custody事务，不能以设备完成替代 | bin先commit_reply，再release_after_terminal；ReplyExpired/Cancelled/AlreadyCompleted等在kernel现有仲裁域处理，其他错误fail-stop。production runtime与lifecycle使用同一bulk terminal事务关闭mapping/owner再terminal。4项formal reply/descriptor fixture通过，只覆盖host机制，不代签实际PTE/TLB/D90。 |
| B22 | 完成或已确认reset后清payload，再归还client窗口 | `execute`所有返回outcome都在Reply前执行`erase_completed_payload`；bin唯一host测试检查header/status/bounce清零、transport与两侧内存保留。它是owned CPU memory fixture，不证明实际DMA同步或整个D90物理scrub。 |
| B23 | 历史与当前证据不混为能力完成 | Device §6.1“截至2026-08-28”段是历史；adapter尚不持ReplyHandle的描述指authority-free机制，不能当作当前outer root没接线。原C3/C4签名/QEMU证据保留，本轮没有重跑它们，也不因本轮host绿灯补签旧门。 |
| B24 | ordinary应用完成需要真实上层闭环 | RawStore/Crypto/Identity/Package启动与现有Block功能不能证明正式工作区、TerminalSession、Native shell、`/app`/`/deps`。既有C5项目承担这些缺口；本轮不改其设计或apply状态，不新建重复实体。 |

可确认的发布顺序由源码链与架构责任边界确定。[RISC-V RVWMO §37.1 的 Memory/I/O Ordering](https://docs.riscv.org/reference/isa/v20260120/unpriv/mm-eplan.html)明确区分R/W与I/O fence集合；[VirtIO 1.2 §2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)规定先有descriptor/entry、再idx、再notification的顺序。未协商event-index时设备仍必须处理多余notification，因此“总是notify”本身不另立缺陷。HiveBase `VolatileVirtioMmio:150`在read/write前后有`fence iorw,iorw`；VU使用相同core不会自动继承该包装。

新执行组为system-services device_data 10、block bin payload helper 1、shared block codec 5、block core/mock 8、MMIO core/mock 3、runtime-native typed-call helper 1、kernel descriptor-policy helper 1、kernel formal_block过滤器5。后者含4个production_runtime fixture和1个formal_runtime continuation fixture，共27主范围+7辅助=34，无failed/ignored。辅助第7项不在最初18个runner输入SHA中；其source在运行后与baseline Git核对一致，不能冒称已具有运行前hash。先前Device审计的测试即使与本轮重叠也不累计为新的独立覆盖。

完整[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/block-data-plane-20261003/README.md)包含原始inventory、8组argv/env/UTC/RC/stdout/stderr/test name、pre/post SHA、清理记录、简化fixture与汇编、baseline/supplemental输入、编号source slices及只读复核器。共享README/plan仅加入本轮index行和证据段，Git提交使用HEAD加本轮操作生成的候选，保留并行M1改动。新项目全部task保持未勾选。
