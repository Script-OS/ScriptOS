# Block adapter 顺序与四项合同修复复核（2026-10-05）

本轮逐项复核四个已提交的合同修复，共16项原任务；源码、限定diff与证据分层相符，未确认新的修复缺陷。同时审查现有[block ordering 项目](../../block-dma-mmio-ordering-integrity/tasks.md)：冻结草稿随后以相同源码SHA提交为2ecd60b6，原5/5任务已勾。实际RV64汇编摘录确认DMA发布/寄存器顺序，设备trace摘录确认读写与reset；Flush、整链终态与完整原工件保留的限制单独列出，不把本项修复或旧C4出口当成本轮正式启动通过。

最初输入冻结于c4779601，发布前已收取2ecd60b6。四个合同修复与block修复按各自提交字节复核，架构文档的并行M1改动不混入；原block草稿与后来提交的字节匹配，两个任务状态时点分别记录。冻结、原提交diff、引用清单与只读验证见[证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/block-ordering-contract-receipts-20261005/index.md)。

| ID | 原task/spec | 独立复核结论与限制 |
|---|---|---|
| P01 | Package 1.1；§256/258/310 | 0f9f2b02：Package grant/Ready为5，assembler grant/Ready为6；接口、receipt与catalog wire仍为1。catalog descriptor与provider bulk policy的operation ceiling均为1，实际provider先DescribeLocalWindow再访问；depth/reserved为0，borrow/right/custody分别约束，不能由一种数值推导另一种。 |
| P02 | Package 1.2；PKG-1 | 限定diff只同步三个指定合同/架构当前段与PKG-1 Status一句。C4只读catalog/assembler准备已有出口；用户staging、Promote和Assembly执行继续归C5，receipt不授执行权，dated checkpoint保留。 |
| P03 | Package 1.3；原C4出口 | 原post-repair acceptance保存同代十一根、真实consumer、新盘与同盘重启；142项唯一host测试、1项ignored和606个raw Write/Flush切点属于原审计。该文档修复及本轮静态复核均未新跑这些测试、ELF或guest，不能签收登录、普通/app/deps或长期PKG-1 VERIFIED。 |
| P04 | Package 1.4；限定同步门 | 原4/4任务已勾；新增链接在提交中解析，运行逻辑、签名链、phase/apply和原cutover任务未改。本轮独立strict与归档读回另记，不把原测试执行重复计入本轮。 |
| N01 | Native uaccess 1.1；current/range/proof | 12edf022：普通range gate仍先检查PROCESS_CONTROL_BUFFER_MAX_BYTES；固定AuditDrain入口另用typed audit-record Write证明，同样校验current identity、mapping/resident与security class。两者不能合并成扩大后的通用范围。 |
| N02 | Native uaccess 1.2；原14项host | 原14项由13项状态/证明fixture及1项源码字符串检查组成，已有原审计归档。修复提案与本轮复核只引用其范围；未声称leaf硬件、SMP或实际fault guest通过。 |
| N03 | Native uaccess 2.1；480/656B | 32+16×8+8×40=480，通用gate仍为480B；AuditDrain固定656B是typed例外。IPC文字指向该例外并保留两页证明，未改ABI、常量或generic gate。 |
| N04 | Native uaccess 2.2；完整/分段copyout | uaccess.rs仅注释及删除dead_code抑制。AuditDrain先full copy成功再提交drain；FaultReceive按revision0→body→final revision后提交delivery；Receive/TakeResult保留各自kernel commit与final revision顺序。本次注释没有把三种提交点统一成一种。 |
| N05 | Native uaccess 2.3；事务边界 | 函数执行体和失败语义未变；完整helper实际存在消费者，分段helper保留各自事务。原host corpus不代签全Native运行、本轮无新fault或ordinary app验收。 |
| N06 | Native uaccess 2.4；限定diff | 原6/6任务已勾。五个路径的提交diff与proposal范围相符，链接可在提交解析；并行ipc.md设计hunk未纳入12edf022。 |
| I01 | Boot import 1.1；C3/C4 codec/profile | 377c45ec：非C4为SOSMMI5/rev5、24-word header/16-word root/domain v5；C4为SOSMMI6/rev6、38/19/domain v6。record/object/page/bulk为3/52/24/16 words，C4追加14项policy与每root3项limits；构建选择唯一decoder revision。 |
| I02 | Boot import 1.2；storage/admission | 16 roots、128 objects、128 bulks；resident ceiling为C3 1024/C4 2048。公式得到37448/65158 words，即299584/521264 bytes。物理arena 4/8MiB与production leaf ceiling 1024/4096分别核对；codec最大存储不是所有最大项同时可准入的保证，transport峰值仍同时受实际物理及leaf预算约束。 |
| I03 | Boot import 1.3；证据与范围 | 原3/3任务已勾；formal build脚本明确选择c4-memory-import。同步只改三份指定正文/索引和本change文档，保留transport-only、实际峰值admission、历史checkpoint；原codec/profile host与C4出口为既有证据，本轮未重建，未授BOOT-1/MM-2 VERIFIED或C5 apply。 |
| R01 | MM retirement 1.1；whole-window prepare | e8bd5cbb：prepare_close在首个effect前预检/预留所有页unmap与retirement，失败逆序撤销已准备前缀。commit_close在原提交保护范围内逐页清PTE、做exact fence并记录closed fact，然后提交window close与Detached/Closing；这里的整窗事务不意味着一条硬件指令原子清所有PTE。 |
| R02 | MM retirement 1.2；逐页recycle/Ready | scrub只在Closing中使用原exact request；prepare_recycle_page联合原retirement、closed-page fact和ScrubbedResidentReceipt。每页commit消费本页token、推进generation并保留进度；全部Recycled才进入Closed，随后才进入ledger/Wait复核与Ready尾段。WindowClosedAwaitingScrub只是旧语义别名。 |
| R03 | MM retirement 1.3；故障证据 | 原3/3任务已勾；两页fixture、Retry、NotReady和丢回复同请求观察已存。首个页成功回收后再注入后页Uncertain、实际硬件fence未验收，文档明确保留空白；未新增最大receipt数组、owner、wire或实现修改，D113/memory-service其他M1 hunk不混入。 |
| M01 | Block 1.1；bootstrap/profile | 冻结现代VU adapter、两个core、HiveBase对照及D121/D124/profile。core只表达寄存器值和queue规则，硬件顺序在private adapter承担；HiveBase现有adapter前后使用iorw,iorw，只作为对照，不改变其实现或profile。 |
| M02 | Block 1.1/2.1；publish | descriptor与available entry先写，原Release后推进/写avail.idx，再notify_queue。冻结草稿在MMIO write前加iorw,o，包含avail.idx写到QueueNotify的W→O边，不依赖普通RAM release自动覆盖device I/O。 |
| M03 | Block 2.1；register read/write | write前iorw,o覆盖先前RAM及MMIO→输出；read前io,i覆盖先前寄存器输入/输出→本次输入，read后i,rw覆盖寄存器输入→后续RAM访问。范围/对齐检查仍在4KiB exact mapping内，两个core及公共ABI未变。 |
| M04 | Block 1.1/2.2；config-generation | read_stable_block_config按generation-before、capacity低/高、block-size、generation-after读多枚寄存器。冻结草稿的io,i显式包含连续I→I；本轮将这个接点反馈给原ordering项目。只冻结了已有io,i的完整源，早期o,i片段不冒充另一份完整源/工件SHA。 |
| M05 | Block 2.2；编译器/硬件证据 | adapter asm保留内存副作用，options没有nomem；源级位置与编译器约束已核。Atlas缓存位置过期且把generic read32错误解析到MockRegisters，本结论依据冻结实际源，不能把该调用边当生产receiver或把source-string当实际ELF。 |
| M06 | Block 1.1/2.3；completion | wait使用原AbsoluteDeadline；ISR read→ACK→再次read确认清零后kernel DeviceAck exact sequence。used.idx按last+1检查，原Acquire后取used head/len/status并交原ticket完成规则；乱值、timeout及ClockEpochMismatch保留原confirmed reset/failstop路径。该静态核对不是新设备completion证明。 |
| M07 | Block 1.1/2.3；reset/reactivate | reset确认device status与QueueReady为0后才交queue reset outcome；Write/Flush保持unknown effect，Read取消。reactivate清DMA、递增checked epoch并要求config完全相符，未重置原绝对deadline或新增重试。新fence覆盖寄存器操作接点，是否实际执行由原ELF/guest收据签收。 |
| M08 | Block 2.2；实际工件 | 发布前收到2ecd60b6：实际ScriptOS RV64 ELF身份38e42baa…，源SHA4049ee95…与本轮草稿相同。留存汇编显示23a8 entry→23ac rw,w→23b4 avail.idx→23b8 iorw,o→23c0 QueueNotify，2580 used.idx→2598 r,rw→used element/status；adapter与reset/ACK调用点匹配源级分析。保留的是188行汇编摘录与ELF身份，完整ELF已清理，Root不能重新hash或重算完整调用图。 |
| M09 | Block 2.3/2.4；验收边界 | 原5/5已勾；216项host、签名raw语义1项与真实guest均属实施收据，Root未重跑。101行trace摘录保留设备Read/Write、ACK、Status=0和queue重新激活；451 Read/16 Write/473成功completion/475 ACK为原完整trace统计，Root不能从摘录重算。六个无Read/Write handler的completion结合VU仅三种请求推断Flush，未直接打印request type；reset观察不是timeout故障注入。完整门因既有847/819、626/610债务RC1，guest于150秒外部TERM，RC0不等于自然完成；无十一根Ready/SRST。本项限定顺序修复接受，不代签整链，也不能解释旧B2144根因。 |
| U01 | 旧H runner；输出接线 | run.sh的H metric与H OK使用完整固定字符串grep；PM putstr逐字节发SYSCALL_PRINT，kernel逐字节转SBI。被检查的字符串输出路径没有包围整串的锁；HiveBase只有自身单helper调用的锁/SIE屏蔽，不能保护PM跨ecall的整条行。此结论只限冻结路径，不宣称全仓库没有锁。 |
| U02 | 82821d3d原guest收据 | 原assembler收据保存`os-services] service-pm: H metric assert: virtio throughput_bps 40513 > simulated 3305`和runner RC1，缺固定前缀；F1/H/F2收口属于其原guest观察，完整runner通过仍不成立。本轮冻结旧文字收据与当前checker/writer，未恢复完整原串口日志或重跑guest；不能据此归因某次特定timer中断。 |
| U03 | C6 J3/C7 K1；旧断言迁移 | 并行M1设计草稿的C6 J3要求逐条保留/迁移/替代/删除旧断言并保存替代证据，C5 terminal C2/C3已规划普通UART driver与可信Terminal；相关未提交设计字节单独冻结在[本轮证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/block-ordering-contract-receipts-20261005/index.md)，不冒充运行完成。精确marker/非原子输出接点交回该清单，不重复立legacy console升级项目，不用宽松grep或旧H成功行代签正式终端。 |

寄存器顺序依据[RISC-V RVWMO §37.1.4.2](https://docs.riscv.org/reference/isa/v20260120/unpriv/mm-eplan.html)：RAM与I/O分别参与fence集合，W→O需要对应约束；不同寄存器读取是否天然有序还取决于强序I/O区域等条件。[Ordering PMAs](https://docs.riscv.org/reference/isa/v20240411/priv/machine.html)区分relaxed与strongly ordered channel，本轮检查的D121/D124/QEMU条款没有给出可替代这里显式I→I的PMA保证。coherent DMA本身不足以证明该条件。[VirtIO 1.2 §2.5.1](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)的generation-before/after检查因此也需要实际访问顺序成立。这里核对适用条件，不声称QEMU已经发生MMIO乱序。

四项合同修复的16/16与ordering的5/5是各自提交的原完成状态，本轮独立接受其限定修正，未重复勾原任务；ordering收据的设备推断、工件留存和整链终态限制继续保留。UART接点留在既有迁移项目。本轮28项审计、六条strict、字节/链接与提交范围检查保全，不扩大C5 runtime、登录、shell、普通/app/deps或整体M1的完成声明；整个OS审计继续。
