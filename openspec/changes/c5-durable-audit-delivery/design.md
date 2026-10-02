# C5 durable Audit delivery decision draft

## Decision status

待用户裁决。本文件不能作为已批准 ADR 或 implementation authority。依据 D131、IPC 启动审计正文、boot-audit-design §后续持久化，以及 OpenSpec config 的缺决策暂停规则。

## Proposed invariant

1. 每个普通或 Audit 持久化跨服务 Invocation 都保留原 OwnCall、trusted context 和 capsule，没有 no_audit、provider 身份豁免或隐式 DelegatedCall。
2. checkpoint 的对象是一个 kernel 证明已闭合并成功交付的固定前缀。EventId 是创建顺序；不能从最大已读序号猜较早 Pending 已结束。seal 必须拒绝穿过 Pending 或未交付 Terminal，明确记录未 Dispatched 撤回的额度边界。kernel 生成不可变 cut、实际 delivery count/digest 与 generation 身份；Audit 不能以自报 count/digest 删除 source。
3. Audit 通过自己独占的 raw domain，将该 cut 的记录、前一 checkpoint 身份和 batch identity 写为不可变对象，再原子推进唯一 Head。durable 成功只来自原 RawStore 已完成 Write/Flush 的精确 receipt。相同 batch replay 必须返回原对象/Head/序号；未知写效果时保留原记录与原 batch，不 Abort 或继续用户业务。
4. 本次持久化产生的全部 OwnCall 记录属于有界待交付后缀，由原 Audit owner 保存到下一批。启动用户门只接受启动业务前缀的 durable checkpoint，并确认后缀拥有真实预留和可用 sink。后缀不是已持久化；崩溃恢复诚实报告最后已提交 checkpoint 及缺失/不确定的下一批。不能把最后一次物理写完成伪装成无限自证的 terminal instant。
5. 不以 Drain、Close 或 slot 复用退款。C5 新的额度归还只发生在 exact sealed cut 的已确认持久交付点，单调推进同一 AuditStream binding 的 acknowledged prefix；重复或错代不产生第二次额度。它归还累计 admission/spool 使用额度，不删除 kernel 尚未交付的 capsule，也不清除 SYSTEM termination facts。D131 的 C3/C4 no-refund 边界作为历史有限 generation 语义保留，C5 用新的无兼容协议。
6. 交付后缀、尚未确认批次和正常请求各有经真实 artifact/页预算验证的上界。spool/存储不足或 sink 失效时，在新增业务 effect 前拒绝并沿原 Unhealthy/D90 收束；不扩成无限队列。空闲时允许保留一个有界 maintenance 后缀，不能为证明最后一次写入而无限制造新批次。
7. stream 只给本代唯一 SYSTEM Audit 的 exact 初始 capability。checkpoint cut/确认不能 Move/Delegate，普通调用不能提交、触发或借用归还权限。新 raw domain 的权限、staging 与有界 I/O 预算随新 signed generation 原子批准；当前四域不隐式扩权。

## Ownership and commit boundaries

kernel 持有未交付 capsule、原 SYSTEM termination fact 和 generation admission；Audit 持有实际 copyout 成功后的记录及持久交付状态；raw-store 独占 Object/Ref/receipt 和块事务 authority；block 独占设备 completion。PM 监督生命周期，assembler 消费真实 checkpoint readiness，不能代签 durable。checkpoint seal、原 raw durable commit、exact prefix acknowledgement 是三个独立线性化点，须保存中间失败和重放状态。

实现前须用现有 stream binding 表达 cut/ack，并证明为何需要的最小状态不能由已有事实导出；不得先造一批 public receipt handles。额度确认不是用户提供 durable bool：只能在唯一可信 Audit 的 exact transaction 下消费 kernel seal，原 raw receipt 的完整绑定验证由 Audit 的业务 authority 承担。kernel 不解析持久对象内容，也不伪称自己观察了物理 Flush。

## Verification required before apply completion

固定 wire/codec 与资源上界后，必须覆盖：较早 Pending 与较晚 Terminal、draft 撤回、copyout 失败、spool/source 满载、seal/ack 错代和重放、batch 部分写与两次 Flush cut、成功但 Reply 丢失、Head first-winner、未知结果停止业务、Audit/raw/block 死亡，以及普通进程伪造 checkpoint/额度确认。Native 最终输入须证明 durable 启动前缀后才允许真实 admission，持续调用超过原 2048 累计上限仍有界，断电后复用原 batch/Head 并报告 uncertain suffix。

## Alternative

另行证明受 kernel 约束的专用 delivery context，可把维护链账目纳入同一持久交付事务。当前没有现成递归闭包证明；该选择需要重新明确每个 hop 的 owner、可信父链、最终不确定性和普通调用隔离。本草案不以这个候选默许 capsule 豁免。
