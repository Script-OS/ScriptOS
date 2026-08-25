# Boot store 机器策略、control state 与受保护 I/O 权威（D123）

> 状态：**已确认**（2026-08-25）。线级格式见
> [`boot-slot-v1.md`](../interfaces/storage-formats/boot-slot-v1.md)，启动事务见
> [`startup-and-exit.md` §2.18.5](../architecture/execution/startup-and-exit.md#2185-bootgeneration-物化事务与-pm-first-线性化)，
> production boot block transport 见 [`D124`](D124-modern-virtio-boot-block.md)，
> 实施状态见 [`plan.md` 的 BOOT-1](../roadmap/plan.md)。

## D123：boot store 不是普通 block namespace

ScriptOS 的 raw store 可以同时承载 boot、SYSTEM metadata 与普通持久对象，但能够决定
machine generation 的字节必须位于用户不可见的 protected boot ranges。三项裁决如下。

1. HiveBase machine generation 内嵌一份 exact `BootMachinePolicy`。它绑定已发现 block
   resource 的 canonical resource digest、预期 logical block size、两个 control page、A/B
   slot range、trust roster、policy epoch、candidate attempt ceiling 与完整 policy digest。
   DTB 仍是硬件拓扑唯一来源，设备 config 仍是 block capacity/feature 唯一来源；policy
   只从这些已发现事实中选择一个 exact boot resource并收窄可访问范围。磁盘 superblock、
   slot header、扫描顺序和“第一个 block device”都不能选择设备、key 或扩大范围。

v1 boot adapter 只接受 512/1024/2048/4096-byte、2 的幂且能整除 control page 的 logical
block size；其他 geometry 必须由后续明确升级 policy/adapter profile，不能在运行时猜测换算。
2. boot-control v1 不是可变长日志，而是两个 4096-byte control page 交替保存完整状态。
   每次只覆盖较旧 page，写完整 page 后执行 durable flush；flush 成功是唯一提交点。恢复时
   只接受 canonical encoding、CRC32C、commit marker 与 policy digest 全部有效的 page，取
   唯一最高 `record_generation`。同 generation 不同内容、两页均坏、generation/attempt
   溢出都进入显式 recovery，不根据裸 slot sequence 猜测。
3. HiveBase 持有 protected boot-control authority。启动期 boot reader/control writer 只能
   访问 policy 中的 control/A/B ranges，只能写 boot-reserved buffer；selected source 在交给
   SoS 前必须停止 queue/DMA并形成只读、VU-invisible source lease。普通 block/VFS namespace
   永远排除全部 protected ranges。运行期 candidate install、last-good acceptance 或失败记录
   只能经窄化的 boot-control operation；若正式 driver 正持有设备，必须先完成 quiesce 与
   exact device-lease handback，再由同一 protected authority 执行，不能让 HiveBase 与 driver
   同时驱动一个 queue。该操作复用既有 private HiveBase gateway，不新增 Native ABI
   `HandleType`。

protected I/O 的最终 production owner 是一个 `PolicyBoundBootStoreIo`，它同时持有 exact admitted
machine policy 与唯一 D124 bootstrap adapter。reader 和 writer 不是两个 queue owner，也不能把
adapter 拆出后再由其它模块提交裸请求。底层 transport 的 raw `submit_read/write/flush` 只允许作为
模块私有机制；跨模块入口必须消费本节定义的 typed authorization。

## 状态与提交边界

control page 保存的是当前完整状态，而不是可独立重放的事件：

```text
BootControlState
├── record_generation + BootMachinePolicy digest/epoch
├── last_boot_attempt
├── LastGood?  = exact (slot, physical generation, sequence, bytes, digest)
├── Candidate? = exact identity + attempts_started
└── InFlight?  = exact boot_attempt + selected source + exact identity
```

选择固定为：分别严格认证 A/B；将 control state 中的 identity 与本次读取到的有效 slot
逐字段对账；未超预算的 valid Candidate 优先，否则选择 valid LastGood；无合法路径则
recovery。选择结果在对外产生 authenticity/source receipt 前，必须先把新的 boot attempt、
candidate attempt 和 exact InFlight 状态写入 inactive control page并 flush。断电留下的
InFlight 在下一次启动中按未完成 attempt 处理；旧启动的 acceptance receipt 不能关闭新
attempt。

一次 control 提交是短生命周期、非阻塞的持久事务，不是同步 trait 回调：

```text
PreparedBootAttempt
  -> WritePending(exact inactive page + request/queue epoch)
  -> FlushReady(exact WRITE completion retired)
  -> FlushPending(same queue, VIRTIO_BLK_T_FLUSH)
  -> DurableReceipt(write + flush + policy/page digest)
  -> BootControlAuthority committed
```

`PreparedBootAttempt` 私有绑定 base active page/generation、唯一 opposite target page、canonical
4096-byte full-state image、selected identity、exact resource与policy digest。authority 在发布
`WritePending` 前必须重查 base仍是当前 active；writer只能据此铸造
`AuthorizedBootControlWrite`，调用方不能传 target LBA或任意 bytes。WRITE completion只说明bounce
已经由设备消费，不能推进control authority；retire该completion后才能从它铸造一次性
`AuthorizedBootControlFlush`。同一queue的FLUSH exact completion产生的
`BootControlDurabilityReceipt`还要绑定write/flush request id、queue reservation epoch、base/target、
record generation与domain-separated full-page digest，authority全等核对后才更新内存state并返回
`CommittedBootAttempt`。

semantic commit transaction只记录上述阶段；descriptor/status/used-index仍只由D124唯一request
journal维护，不能再复制一套transport状态机。Pending由启动编排的deadline polling反复推进；事务
Drop、completion错配、IOERR、reset uncertainty或flush结果不确定均不得生成durability receipt。
在任何持久回执前authority保持旧state；一旦设备结果不再可证明，bootstrap owner与queue必须
fail-closed保留/隔离，后续只能按双页recovery判定磁盘事实，不能换bytes、换target或用测试/泛型IO
实现继续铸造生产提交。

Candidate 只有在 exact PM StartCommit、全部 required roots 的 Ready contract、persistent
store recovery 与 durable acceptance receipt 均完成后，才可原子提升为 LastGood并清除
Candidate/InFlight。失败只关闭同一 InFlight；candidate 的 attempt 已在启动前扣除，不得在
失败记录时重复计数。达到 ceiling 后只能回退仍然有效且 identity 不同的 LastGood；没有该
路径即 recovery。

CRC32C 与双页协议只防 torn write、随机损坏和正常写入路径的意外回退，不提供签名或硬件
anti-rollback。slot Ed25519 签名仍只证明 bundle 完整性；没有 platform monotonic counter 时，
离线回放整块 disk 仍超出 M1 保证。

## 设备所有权与内存边界

- `BootMachinePolicy` 的 resource selector 必须与 D121 inventory 中一个 exact block resource
  唯一匹配，再与设备报告的 capacity/logical block size 对账；零匹配、多匹配或任一 range
  越界/重叠都在任何 I/O 前失败。
- boot reader 使用独立、预留且有界的 queue/bounce/source storage。它不使用 D122 Native
  runtime heap，也不把 DMA/shared buffer 伪装成普通 anonymous heap page。
- protected reader 不接收裸 LBA、block count 或 caller 自报的 source 长度。它只消费
  `BootMachinePolicy` 与已认证/已提交的 attempt，因而只能生成两张 control page、两个 slot
  canonical header 和 durable InFlight 所选 payload 的 exact read plan。固定读取必须是完整
  4096 bytes；payload 按不超过 4096 bytes 的逻辑块对齐 transfer 读取，末块超出 signed
  `bundle_bytes` 的 tail 只能留在 private bounce/scratch，不能进入 source view。
- selected-source allocation 只能消费 `PreparedBootAttempt` 从已认证 header 长度铸造的一次性
  move-only permit；reservation authority 不提供 `prepare_source(usize)` 或其它裸长度入口。
  payload I/O 还必须持有 durable flush 后产生的 `CommittedBootAttempt`，故“认证 header 后预留
  容量”不等于“可以在 InFlight 前读取 payload”。
- authenticity receipt 只证明某次验证；source lease 继续绑定
  `(boot_attempt, physical_slot_generation, source_lease_epoch, bytes, digest)`。SoS 完成全部
  root 物化后，HiveBase 对 exact success/rollback key 幂等消费、停止 reader/DMA、scrub 或
  回收 source，再返回分型回执。
- `VerifiedBootSlot` 还必须绑定产生这次真实性事实的 exact boot-reservation epoch。seal 除了
  对账 length/digest/attempt，还要核对被 move 的 `BootSourceReservation` 正是该 epoch；禁止
  用 reservation A 验证后，把同长度但未验证的 reservation B 与真实性回执拼接。这里的内存
  reservation epoch 只防本次运行期 backing substitution，不替代持久的
  `source_lease_epoch = boot_attempt`。
- v1 每个已经 durable commit 的 `boot_attempt` 最多铸造一份 source lease，故固定
  `source_lease_epoch = boot_attempt`。它来自 HiveBase 双页 control authority而非 slot/disk
  payload，并随 attempt 跨掉电严格递增；同一 attempt 的 buffer 重读不得重铸 lease，确需
  重读必须先提交新的 attempt，不再额外维护一份来源不明的 persistent epoch ledger。
- source release 后 boot reader 的数据读取权永久关闭；后续正式 block driver 得到的是排除
  protected ranges 的 data-plane lease。罕见的 boot-control mutation 必须显式 quiesce并归还
  lease，完成后再重新授予，不能保留双 owner 或后台旁路。

## 实施顺序

1. 固定 authority-free control page decoder/encoder 与 host corruption/power-cut tests；
2. 实现 HiveBase policy validation、A/B selector、attempt transition 与 source-lease authority；
3. 从 D121 exact resource 和唯一 HPA ledger 分别建立 boot-only modern VirtIO adapter 与
   queue/source reservation authority；queue 的 8KiB transport view 和 source view 不共享
   backing、owner 或 epoch；
4. 先认证A/B canonical slot header：第一阶段API只能接收exact 4KiB header、physical slot
   capacity与machine roster，并产生attempt-bound `AuthenticatedBootSlot`；不得同时接收bundle slice，
   也不得提前生成`BootBundleAuthenticityReceipt`。再选择唯一identity，由 `PreparedBootAttempt`
   铸造一次性 exact-length allocation permit并保留 selected source，提交InFlight；只有
   `CommittedBootAttempt` 才能授权读取该 slot 的 payload。reader 的设备边界只接收由 policy
   生成的 typed read plan，不暴露裸 LBA。最后从同一 reservation 验证payload的exact length、
   digest与inner sequence，生成绑定 exact reservation epoch 的 `VerifiedBootSlot`；source
   seal/lease必须消费该payload-verified事实，未认证disk length不得直接驱动HPA allocation，
   已验证事实也不得与同长度的另一个 reservation 拼接。seal同时move exact D124 source
   reservation与physical quiesce receipt，
   从类型上永久删除mutable source view；source closure在调用SoS前联合预检backing owner与device
   `Quiesced(source-open)`，exact-idempotent回执成功后才以不可失败本地提交释放scrubbed backing并
   推进`Quiesced(source-closed)`；
5. 接 SoS source-release/rollback private gateway与 inventory `Discovered -> Bound -> Frozen`；
6. C3 test BootGeneration 从 raw slot 启动，随后删除 QEMU loader/root bytes 权威。

任一较早机制测试都不能冒充第 6 步的 production boot 证据。
