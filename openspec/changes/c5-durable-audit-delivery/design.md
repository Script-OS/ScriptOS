# C5 durable Audit delivery

## Decision status

2026-10-03 用户确认 [D136](../../../docs/decisions/D136-bounded-asynchronous-audit.md)：普通业务可以先成功，审计随后落盘；断电可能丢失有界的成功业务审计；容量压力先暂停新业务。按实验性 OS 的范围完成最小闭环，不追求零损失和精确丢失统计。

保证与工程语义已由D136/D139收敛：闭合创建前缀、一次一批、stream内有界状态和exact ack。A1 local window/typed wire已有有限实施和独立复审；真实持续预算与持久consumer仍由A2–A4交付，不再有待用户裁决的语义门。

## Goals / Non-Goals

**Goals**：有界收集、异步批量持久化、确认后回收额度、容量背压、重启识别最后有效 checkpoint，以及首次用户激活前的启动审计持久门。

**Non-Goals**：业务与审计原子提交、零审计损失、精确恢复丢失条数、无限历史保留、完整查询/隐私系统、同代 Audit 自动替换，以及为审计新增管理服务或通用事务层。正常关机保证已由[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)确认，关闭接口由对应change完成。

## Current implementation evidence

历史 C3/C4 collector 将成功 Drain 的定长记录追加到易失 spool；累计不退款和耗尽即 Unhealthy 属于有限 generation 的历史合同，不是 D136 的容量压力目标。

SYSTEM Audit 复用原 SystemAudit domain、RawStore operation 和 MM owner window：先发布 collecting Ready，再恢复 domain-local Head；按 ReadProgress 的闭合创建前缀排序、取最多 99 条记录的 64 KiB 批次，原 durable ObjectPut、exact Head CAS 和最终 ReadRef 一致后才 exact ack 并保留未确认 suffix。2026-10-09 A2已完成首批真实提交/完整回读及Head前后两个原盘重启，见[有限运行证据](evidence/20261009-a2-system-durable-restart.md)。NORMAL仍使用collector，独立B3通道尚未交付；持续批次、净维护额度、压力暂停与完整资源门归A3，不能由首批或host通过代签。

## Minimal delivery design

1. kernel 保留未交付的调用记录，Audit 在有空位时 Drain 到有界缓存。Drain 只转移 RAM 中的保存责任，不代表落盘，不归还累计额度。
2. Audit 选定一批记录，复用 raw-store 写入批次和提交位置。按D139从已闭合、已交付的创建前缀取批次；一次只处理一笔，先做简单的串行路径。
3. raw 持久提交成功后，Audit 确认对应批次，原 stream 回收相应累计额度。重复确认不得重复归还；不能释放尚未交付的 capsule 或清除独立终止事实。
4. 这次持久化新增的实际跨服务 Invocation 仍正常记录，进入后续批次。Drain/Wait 等本地机制不新增 Invocation。业务持续运行时继续批量交付；空闲且业务记录已持久后，允许保留有界维护尾部。
5. 普通业务达到高水位先暂停准入，为已准入操作收尾和交付留资源。空间恢复后继续准入，不新增无界等待队列，也不覆盖旧记录腾位置。

创建顺序与完成顺序不同：较早调用仍 Pending 时，后面的 Terminal 可以 Drain，但不能把最大已读 EventId 当成完整前缀。观察超时也不能直接替代真实 Terminal；已记录的未知效果终局不等于业务没有发生。闭合边界沿既有binding的Pending/TerminalUndelivered/Delivered/Withdrawn-before-dispatch表达；ReadProgress/SealPrefix/AcknowledgePrefix复用唯一AuditStream，未dispatch撤回参与闭合与退款但不制造Terminal，无公开receipt handle或kernel摘要。

例如已确认到 100，本次固定 101–200；写入又产生 201–218，则本次只确认至 200。后续事件可能含并行业务，不全是维护记录。这些数字只是说明，损失上界来自整个未持久窗口，不保证最多丢一批。

## Ownership and commit boundaries

kernel 负责未交付记录、准入额度和终止预留；Audit 负责已交付记录和持久批次；raw-store 负责持久对象、Head 与原存储回执；block 负责设备操作。Audit 是既有可信 owner，由它验证原 raw 成功事实，kernel 不解析磁盘内容或假装直接见证 Flush。

固定批次、raw durable commit、额度确认是不同步骤，分别处理失败即可，不引入跨服务通用事务。首次用户激活执行方消费真实 checkpoint readiness；D135 的加载器负责所声明依赖的编排，不能代签持久结果。基础 OS Ready 不等待上层持久 sink，首次用户激活门保持。

## Capacity and failure limits

选定有限缓存、批次阈值和维护预留，覆盖必要的记录槽位、RAM、raw staging 与 I/O；真实数值由实现工件核算。验证连续批次能释放足够额度、压力时仍能落盘，避免把整个额度都交给新业务。不要求支持任意负载或所有故障下持续前进，超出能力时可以暂停或停止相应路径。

D132 下每个 kernel 独立核算。如果 normal Audit 的落盘经过本机 gateway/SYSTEM 服务，需要检查各实际参与方的有限资源，不建立全机 EventId 或共享退款权。部署固定每kernel独立Audit，normal经B3通道持久到SYSTEM raw中的独立domain。

容量压力先暂停已获确认。Audit是本地Foundation根，其死亡沿原根失败合同收尾；sink压力先关普通业务准入，raw未知效果停当前路径；不自动增加全机重启策略。原 raw 判定写效果未知时，遵守其 fail-stop/下代恢复合同，不换 ID 重发未知写。

RAM 额度循环不代表磁盘历史无限增长。没有获准删除/回收路径时，满盘可以保持业务暂停；历史保留与物理回收不混入本 change。

## Recovery

重启先按原 raw 合同 mount，再识别最后有效批次/Head。孤立批次对象不能当作提交成功；Head 已持久而旧 kernel 尚未确认，不影响该批次的持久事实。新代建立自己的 stream，不复活旧 handle、旧操作 ID 或 RAM 额度。

提交回复丢失或结果未知时，同代不假装失败后重新写一遍，下代按实际持久状态判定。恢复只说明最后有效 checkpoint 及其后可能有未持久记录；不推算准确丢失数量，不根据审计元数据撤销或重放业务。

## Verification and implementation slices

先覆盖六类验收：正常批量交付和额度复用；高水位暂停后能继续落盘并恢复；重复/错代确认不释放错误额度；较早 Pending 不被最大已读 ID 跳过；关键提交点断电后认对最后 checkpoint；满盘或未知写效果时停止继续业务。首次激活另验证启动记录确已持久。不要求穷举所有并发组合，更强恢复能力单独立项。

实施顺序固定A1窗口与codec→A2持久批次→A3压力和实际预算→A4启动/关闭consumer。checkpoint触发先返回Accepted并终结Invocation，Audit再推进，避免同步等待自己的Terminal。完整任务见implementation-plan；本文件不代签实现。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出A1–A5的前置、模块、提交/失败和验收。当前A1已复审，A2已完成SYSTEM有限T3/T6，证据见[tasks](tasks.md)；NORMAL B3、持续压力/资源、激活/关闭及TerminationFact仍开放，不能归档整个change或关闭M1。

### A3 d11：Package query 的有限 Raw Start 重试

producer32 的公开 trace在exact父content query中观察前九个Raw调用成功并Close，末次ReadRef的Start返回规范`[10,0,0,0]`，未创建Invocation，随后父Package返回Unavailable。它不定位内核WouldBlock的具体原因，public observer不直接记录descriptor Close；Close-success前置由固定的`boot_invocation::StartRefused`控制流保证。

重试只放在原`raw_query_call`的query budget分支，Ready前bootstrap保持。首次Clock计算一个clamped logical end，重试核同epoch及sample<同end，不重新起relative window；只有typed StartRefused(WouldBlock)可在成功Close后Yield，最多原shared四次attempt。每次attempt在Clock/custody前核原累计余量，再预扣一个完整Raw Start与保守nested Block读界。仅已Close、无Invocation的规范WouldBlock保留一次Raw Start成本，释放从未执行的Block预留；成功Range只结算本次完整backing total，其它失败全额保留，原2048不增加。ReadRef界33、余量34时，一次拒绝加一次完整成功恰好消耗34；把两次都扣33会错误计入未执行的Block并拒绝该有界工作，因此不采用全额扣留的额外保守策略。拒绝达到第四次不再Yield或Start；Yield、Clock、descriptor/Invocation Close、terminal/unknown及其它状态保持原错误出口。host覆盖成功/耗尽、原end/epoch、累计不足和失败custody；原actual producer资源门与Native验收分别保留，不以此代签全局压力或Native容量拒绝。
