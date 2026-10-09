# Tasks: 有界异步审计

> A1本地窗口与typed接线已复审；A2已完成SYSTEM Audit v2首批持久提交、完整回读和两个持久点的原盘重启。持续压力、两侧资源、激活/关闭consumer及D90事实持久投影仍开放。NORMAL持久通道归B3另验；本change与完整M1未完成。实施步骤见[implementation-plan.md](implementation-plan.md)。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐A1–A4实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. A1机制及后续真实consumer

- [x] 2.1 交付有界创建序窗口、withdraw/drain/唯一seal/exact ack及唯一shared typed wire，限定接受Git `2c4ec4dc` 的local window/接线，证据见[A1独立复审](../poc-to-target-cutover/reviews/20261005-a1-closed-prefix-review.md)。本项不签署持续持久交付或当前正式启动。
- [x] 2.2 A2：实现Audit自域批次/Head durable提交、原operation恢复及exact ack。限定SYSTEM Audit v2/domain 5：实际首批99条完整Raw回读；Head前与Head后未ack两个停点均从原盘重启，新Raw session恢复并exact ack；恢复盘中旧Head批次也已独立完整回读。见[20261009 A2证据](evidence/20261009-a2-system-durable-restart.md)。不代签NORMAL B3、同stream持续批次、A3–A5或完整M1。
- [ ] 2.3 A3：交付真实profile/栈/页/维护预留、持续压力暂停与恢复，验证normal/SYSTEM两侧净额度和满盘停止。
  - [x] 2.3a 修复实际M1 D130回收栈门：原只读扫描改为单个完整current-page observation，保留alias/PTE双向闭包及reservation门；真实D130-J同页双GVA/跨地址空间保留与scrub回归通过，新工件原51个runtime roots全部通过。见[20261009栈证据](evidence/20261009-a3-d130-stack.md)。此资源子片不关闭2.3的压力/两侧预算。
  - [x] 2.3b 修复Ack后再次满窗的原容量失败闭包：同一Arena事实捕获exact acknowledged cut，Arena重核与ledger三个门校验同一边界；零Ack及真实Drain/Seal/Ack/refill下的first-cause/wakes/后续RootLoss回归通过。见[20261009容量事实证据](evidence/20261009-a3-ack-capacity.md)。此子片不代签普通高低水位暂停/维护预留或正式guest复合失败路由。
  - [x] 2.3c 将同一次 Package query 的所选范围提取合并到原完整验证遍历，复用现存临时 Native payload，provenance 仅暂存范围交集；保留当前 trust、完整 Raw ObjectID/映射/native、尾 Ref、deadline 与未知效果停止，完整服务host 308/0/0及新Package原栈门126976/131072通过，见[实际证据](evidence/20261009-a3-package-single-pass.md)；不代签2.3d。
  - [ ] 2.3d 为早期 Pending 内的跨层工作建立有限成本上限，并交付普通高低水位、维护/终止预留及其真实压力闭环。须同时核 Raw 内 nested Block 工作和 DescribeCapacity claim 扫描，不能仅以 Raw 调用数或单批成功代签。
    - [x] 2.3d.1 将 Package 已认证 owner window 与既有64 KiB Raw请求/scratch界对齐，按窗口完成catalog/record/mapping读取；核实原ELF/profile/MM/Ready几何、完整验证拒绝与原工件资源门。原四组host2591/0/30、新Package原栈门126976/131072及实际16页profile/原startup页门通过，见[证据](evidence/20261009-a3-package-window.md)。此有限前置不关闭跨层总工作/DescribeCapacity扫描/压力预留。
    - [x] 2.3d.2 将Raw运行期每个Block Read/Write/Flush的队列重试限定为既有shared四次尝试界，保持同一绝对deadline、原Terminal/close custody与unknown-effect停止；读/首Write的effect-free队列耗尽返回ResourceExhausted，已Write后或Flush耗尽必须Fatal。完整服务host 313/0/0、新Raw/Block原栈门65472/12208（均限131072）及kernel/HS原门通过，见[证据](evidence/20261009-a3-raw-block-retries.md)。此计数前置不关闭整段跨层预算/水位/持续压力。
    - [x] 2.3d.3 将Package query既有counter改为累计Raw加nested Block Start上界，按完整backing total保守预扣/成功结算，保持原绝对deadline/完整验证/custody/尾Ref；完整四组host2601/0/30、新Package原栈126976/131072及kernel/HS原门通过，见[证据](evidence/20261009-a3-package-storage-budget.md)。不代签MM、DescribeCapacity或全局压力预约。
    - [x] 2.3d.4 为每次已Ready Raw请求复用一个plain u32累计Raw/Block Start计数，成本上限2048，包含已创建的父Raw及DescribeCapacity完整claim-range/Object扫描；同一绝对deadline内每次实际Block尝试扣一次，嵌套函数不得重置。首次render/Write前以checked `4 × (W + 4)`核整段plan余量，effect-free不足沿原Provider recover/drop/scrub拒绝，已Write后或Flush的unknown/耗尽保持Fatal。完整四组host2604/0/30，新Raw原栈65472/131072、kernel51 roots/HS/Assembler有限资源门通过；实际调用闭包、七custody/六cleanup与633源绑定见[证据](evidence/20261009-a3-raw-whole-budget.md)。不关闭MM、pre-Ready、全局窗口预约、高低水位或A3压力闭环。
    - [x] 2.3d.5 将SYSTEM Audit原独立Raw owner window与既有64 KiB请求界对齐，复用原writer及完整batch verifier完成单窗写入/恢复，核machine/profile/ELF/MM/Ready、原custody/Head/CAS/exact Ack及实际工件资源门；保持原spool、batch、Raw物理页及工作上限。实际四组host2605/0/30、原producer20调用/17输出、Audit原栈21840/131072及kernel/HS/Assembler/profile门通过；完整九root启动resident2523/2560（余37页），见[证据](evidence/20261009-a3-audit-window.md)。此有限成本前置不关闭全局窗口预约、维护净额度、MM、普通水位或持续压力。
    - [x] 2.3d.6 将未交付审计capsule槽位耗尽与累计窗口失败区分：仅前者在原Invocation/charge/wait source/EventId/队列及附件效果前返回WouldBlock，沿现有Raw Read四次尝试/yield与同deadline恢复；实际Drain后再次准入，累计满窗及invalid audit保持原AuditUnavailable/fact/失败路由。原64槽/2048窗、权限、wire、Read/Write/Flush/custody矩阵不扩展；host36 kernel1251/0/4、services322/0/0与实际producer19资源门通过，Native Raw在64次实际Drain后按原BlockRead/deadline/80字节descriptor重试，完成Wait/Take/close；独立有限恢复准入通过，见[证据](evidence/20261009-a3-capsule-native-recovery.md)。共用producer19的原严格首次/同盘重启另由F1 2.1.2r验收，不代签2.3d整体、MM恢复或整个补充诊断PASS。
    - [ ] 2.3d.7 修复实际Package原MM owner-window Start的零效果WouldBlock拒绝：复用AcquireBulkBufferWindow原四次attempt、同request/profile/绝对deadline，与provider Pending共用上限；仅无Invocation的Start拒绝可yield重试，第四次拒绝原样返回，不增加第五次或尾yield。成功Start后的Wait/Take/close、terminal Transport/Delivery及Clock/yield错误不重试；原owner映射、资源门和严格guest另验，不代签全局MM/压力预约、2.3d.6或F1。
    - [ ] 2.3d.8 独立处理shared acquire_bulk_window的Audit/Assembler Start背压策略：保持原request/profile/owner验证、同绝对deadline及Pending共享四次界；仅零payload、无Invocation的canonical Start WouldBlock可重试，其它Start状态、非canonical回复及Clock/yield错误停止，已启动调用沿原清理路径；按实际caller核进展路径并验失败清理/原工件门，不以推广Package的yield分支代签Audit自释放capsule。
    - [ ] 2.3d.9 独立处理Audit自己未创建父Invocation时的MM/Raw Start背压：仅零payload、无Invocation的canonical Start WouldBlock在原未用spool尾部有限Drain后按同request/deadline重试；其它Start状态、非canonical回复、Clock/yield及descriptor close错误停止，保留descriptor close前置、每逻辑请求有限次数、原累计工作界及满尾/未知效果停止；真实Drain commit与重新准入另验，不增加Seal/Ack退款、窗口额度或混入全局维护预留。
  - [x] 2.3e 独立修复原 Native sort 资源证明的预存 module fingerprint 债务：重新核对共享 composition 拆分后的完整源码闭包，保持原四类排序数量/递归界与未知类型拒绝，恢复原 Package 128 KiB 栈门；见[实际证据](evidence/20261009-a3-native-sort-closure.md)，不代签Assembler/完整M1。
    - [x] 2.3e.1 独立补齐SYSTEM Audit既存排序的资源证明：仅绑定select_prefix原656字节record/u64 key、2048条入口界与Rust排序源码，拒绝未知类型/算法或闭包变化；用旧、新实际Audit工件执行原Native门，保持原Package证明及128 KiB限额。实际旧/新Audit栈24544/21840（限131072）及两套完整namespace各10项guard测试通过，见[证据](evidence/20261009-a3-audit-sort-proof.md)。本项不实现窗口、压力预约或MM生命周期。
  - [x] 2.3f 将原Native call-depth验收绑定到同一真实批准RootImagePlan的Stack mapping与启动SP，正式producer写completed前强制执行；复用canonical reader、实际Manifest/同次host库及原Native门，以完整plan/image/ELF/Entry/Ready绑定并按`min(131072, initial_sp_top_offset - max_stack_random_padding)`收紧预算。producer17原20调用/17产物、SYSTEM9/NORMAL4全13根通过，Package126976/130800；真实Audit六项回归、交付helper六坏输入与原AWK短界拒绝通过，新HS123552/131072及独立审查通过。见[证据](evidence/20261009-a3-native-stack-plan.md)。清理本轮native17 1598063718字节；不关闭2.3g、动态压力、F1或M1。
  - [x] 2.3g 收紧原call-depth的stack-domain boundary为完整实际符号；取消普通`_end`和同leaf namespace豁免，按同ELF唯一FUNC地址解析NOTYPE header别名；原真实failstop自跳明确SIZE0，不作后缀boundary。复用既有fixture入口实际九拒绝/三exact及原五组通过；Native13、kernel原51+bootstrap、HS原预算全部通过。正式S补restore切SP前Rust闭包LIMIT0，正例0、同图SIZE16负例拒绝；独立有限审查通过。见[证据](evidence/20261009-a3-stack-boundaries.md)。不指称实际溢出、压力或guest原因，F1/M1仍OPEN。
- [ ] 2.4 A4：将异步checkpoint状态接入两侧启动/首次激活与关机业务cut；触发不得等待自己的Terminal，真实consumer与guest另验。

- [ ] 2.5 A5：独立定义并交付 D90 `TerminationFact` 的无权限投影与异步持久交接。由真实 Audit 服务消费经 D90 联合门绑定的事实；A5 与 2.2 的 `InvocationTerminal` 批次/记录分开，A2 的 Head/ack 本身不作为 TerminationFact 的 durable 证明。D90 完成路径不得等待用户态 copyout、分配、IPC 或 durable sink；投影不得携带内部 attachment、`RawHandle`、capability/grant 或其他权限凭据。RAM ledger 仍是易失源，不能记作落盘。验收必须覆盖真实 consumer、持久提交及回读、以及新 Raw mount 恢复已提交投影；A2/A4 的证据不能替代 A5 验收。
