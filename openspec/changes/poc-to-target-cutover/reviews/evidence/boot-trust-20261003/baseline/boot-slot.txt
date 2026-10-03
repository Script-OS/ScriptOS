# Protected boot slot v1.1

> 状态：**versioned normative specification**。本文固定 M1 raw store 的 A/B boot slot
> 外层认证、写入顺序和选择边界；内层 `BootServiceSet` 见
> [`boot-bundle-v1.1.md`](boot-bundle-v1.1.md)。

发布名遵循 [`../versioning.md`](../versioning.md)。slot/control `version = 1`、magic 与 digest
domain 表示 major family 1；本次命名为 v1.1 不改变磁盘 bytes。

唯一 Rust wire/strict-verification mechanism source 为 `crates/shared/src/boot_slot.rs`；
`boot-auth` feature 只由 HiveBase machine-trust consumer 启用。是否信任哪组 key、当前
boot attempt/slot range/trust-policy epoch 与 boot-control state 仍属于 HiveBase authority，
不因 pure verifier 位于 shared crate 而下放。完整 authority 裁决见
[`D123`](../../decisions/D123-boot-store-control-authority.md)。
QEMU M1 的 production transport 固定为现代 VirtIO MMIO Version=2，见
[`D124`](../../decisions/D124-modern-virtio-boot-block.md)；本文名称中的 v1 不授权 VirtIO
Version=1 或任何 legacy fallback。

## 1. 威胁与能力边界

v1 使用 HiveBase machine generation 内嵌 trust roster 中的 Ed25519 public key 对每个 slot
独立认证。磁盘提供的 public key、key id、sequence、digest 或 selector 都不是 trust
anchor。HiveBase 必须用 roster 中 exact key 执行 strict Ed25519 verification，随后重算
内层 bundle BLAKE3-256，才能签发 `BootBundleAuthenticityReceipt`。

M1 QEMU 没有 TPM/secure element/硬件单调计数器。因此 v1 明确提供：

- 对未持有 signing key 的磁盘篡改、伪造和 torn write 的检测；
- SYSTEM-reserved boot-control state 对 accidental rollback/boot-loop 的 durable
  best-effort 防护；
- **不承诺**抵抗攻击者把整块磁盘（slot + boot-control state）回滚到一份旧但合法签名
  的快照。硬件 anti-rollback 只有接入 platform monotonic counter 后才能标为安全不变量。

任何实现或 UI 都必须如实报告 `SignedIntegrity + PersistentRollbackFloor`，不得显示
`HardwareAntiRollback`。

## 2. 物理槽与写入事务

- HiveBase machine generation 必须内嵌 exact `BootMachinePolicy`：machine-policy epoch、
  canonical block-resource digest、预期 logical block size、两个 control page range、两个 slot
  range、candidate attempt ceiling、trust roster 与整个 policy 的 domain-separated digest。
  DTB/设备 config 仍分别提供拓扑和 capacity/features；policy 只选择并收窄已经发现的 exact
  resource。磁盘 bytes、枚举顺序、固定 virtio slot 或“唯一/第一个 block device”均不是选择权威。
- 所有 policy range 必须按实际 logical block size 对齐、互不重叠、checked end 不越设备
  capacity，并落在 normal block namespace 明确排除的 SYSTEM protected set 中。零/多 resource
  匹配、logical-block mismatch、range overlap/overflow 都在任何磁盘写和 source receipt 前失败。
- raw store 为 boot 保留两个等长、用户不可见且普通 block data plane 不可写的 A/B slot；
  exact LBA/range 来自 `BootMachinePolicy`，不由 workspace quota、disk superblock 或 bundle 自报。
- 每槽 offset 0 是 4096-byte header block，内层 bundle 固定从 offset 4096 开始。header
  声明的 `slot_bytes` 必须等于 boot reader 当前 exact protected range；bundle 必须完整落在
  该 range，checked end 不越界。
- 更新只写 inactive slot：先写 bundle 与 zero padding并 flush/barrier；再一次写完整 header
  block 并 flush/barrier；最后把 candidate 完整状态写入 inactive control page 并 flush。header torn、
  bundle torn 或任一 flush 未确认都只留下 invalid candidate，不改变旧 last-good slot。
- 不存在一个未经认证、可直接选择任意 bytes 的 mutable selector。启动时两个 slot 各自完成
  header signature + bundle digest + inner canonical 门后，boot-control policy 才能在 valid
  candidates 间选择。
- 被选择 bundle 的读取结果必须进入独立 boot-reserved source lease：对 SoS 只读、对普通
  VU 不可见，并且在交接前停止可能写该 buffer 的 block DMA/bounce attachment。slot
  authenticity receipt 只证明验证时 bytes，不授予“以后重新读取该 LBA”的权利。source
  lease 要保持到 SoS 返回绑定 exact source epoch/bundle digest 的 resident materialization
  receipt；随后先撤销 reader/DMA 路径，再回收或 scrub buffer。不能直接把设备共享 ring、
  mutable bounce page 或 workspace Buffer 当作 root 镜像来源。
- `source_lease_epoch` 不在 slot header 中，也不能由磁盘选择；v1 每个已 durable commit 的
  `boot_attempt` 最多铸造一份 buffer lease，并固定 `source_lease_epoch = boot_attempt`，随
  `BootBundleSourceLeaseReceipt` 私下交给 SoS。相同 slot generation/digest 的重新读取必须先
  提交新的 attempt，从而得到新 epoch；旧 resident/
  rollback receipt 不能释放新租约；SoS rollback 后也必须保留已消费 epoch 高水位并拒绝
  相同或更小 epoch 再次进入 generation transaction。
- boot reader 的 virtqueue、bounce 与 source buffer 必须来自 boot-reserved、固定上限且普通
  VU 不可映射的 storage；不得使用 Native runtime heap。设备读取结束后先停止新提交、
  quiesce/reset queue并证明 DMA 不再访问，才可把 selected buffer seal 为 source lease。
  quiesce 未确认时不得把“最后一次 read 已返回”当作 immutable source 证明。

## 3. Header block

header block 恰为 4096 bytes；全部整数 little-endian。`header_bytes=256`，offset 256..4096
必须为零；所有 reserved/unknown flags 非零都拒绝。

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSSLOT1` |
| 8 | 2 | version | `1` |
| 10 | 2 | header_bytes | `256` |
| 12 | 2 | signature_algorithm | `1 = Ed25519` |
| 14 | 2 | flags | `0` |
| 16 | 8 | slot_bytes | exact protected slot capacity，≥ 4096 |
| 24 | 8 | physical_slot_generation | 非零；同一物理槽每次完整重写递增，防运行期 ABA |
| 32 | 8 | generation_sequence | 非零，必须等于 inner header；供 rollback policy 比较 |
| 40 | 8 | bundle_offset | canonical 值 `4096` |
| 48 | 8 | bundle_bytes | `1..=64 MiB`，checked end ≤ slot_bytes |
| 56 | 8 | reserved | `0` |
| 64 | 32 | signing_key_id | HiveBase trust roster 的 opaque exact id；不从 disk key 推导 trust |
| 96 | 32 | bundle_digest | Boot bundle v1.1 domain-separated BLAKE3-256 |
| 128 | 64 | signature | Ed25519 signature over exact bytes `[0,128)` |
| 192 | 64 | reserved | 全零 |

signature 覆盖 magic/version/algorithm、exact physical slot generation、generation sequence、
slot/bundle bounds、key id 和 bundle digest。使用 `verify_strict`，拒绝 malformed/weak key、
non-canonical signature 和 unknown algorithm；v1 不协商或 fallback 到其它算法。

`signing_key_id` 只做 roster lookup。一个 trust roster 内 key id 必须唯一，roster 本身有
nonzero `trust_policy_epoch`，并属于 HiveBase machine generation。key rotation 使用新 machine
generation 的 overlap roster；disk 不能通过携带新 public key 自行扩张 roster。

## 4. Boot-control page v1

boot-control 使用两个 exact 4096-byte page 交替保存**完整状态**，不是在启动路径解析可变长
日志。全部整数 little-endian；`header_bytes=320`。offset 320..4080 必须全零，CRC32C 位于
4080，offset 4084..4088 为零，最后 8 bytes 是 durable commit marker。CRC32C 使用 Castagnoli
多项式，覆盖 exact bytes `[0,4080)`；它检测 torn/random corruption，不是 MAC 或签名。

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSBCTL1` |
| 8 | 2 | version | `1` |
| 10 | 2 | header_bytes | `320` |
| 12 | 2 | record_bytes | `4096` |
| 14 | 2 | flags | bit0 LastGood、bit1 Candidate、bit2 InFlight；其余为零 |
| 16 | 8 | record_generation | 非零、每次 durable mutation 严格递增 |
| 24 | 8 | machine_policy_epoch | 必须等于当前 `BootMachinePolicy` |
| 32 | 32 | machine_policy_digest | 必须与当前 policy constant-time 全等 |
| 64 | 8 | last_boot_attempt | 尚未启动可为 0；每次 selection commit 严格递增 |
| 72 | 4 | candidate_attempts_started | 无 Candidate 时为 0；上限由 machine policy 决定 |
| 76 | 4 | reserved | 0 |
| 80 | 64 | LastGood identity | flag 未置时全零 |
| 144 | 64 | Candidate identity | flag 未置时全零；与 LastGood 不得占同一 physical slot |
| 208 | 8 | InFlight boot_attempt | 必须非零且等于 `last_boot_attempt`；无 InFlight 时为 0 |
| 216 | 64 | InFlight identity | 必须全等于 selected LastGood 或 Candidate；无时全零 |
| 280 | 1 | InFlight source | 0=None、1=LastGood、2=Candidate |
| 281 | 39 | reserved | 全零 |
| 320 | 3760 | zero padding | 全零 |
| 4080 | 4 | CRC32C | exact `[0,4080)` |
| 4084 | 4 | reserved | 0 |
| 4088 | 8 | commit marker | ASCII `SOSCMT1!` |

每个 64-byte slot identity 的编码如下：

| relative offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 1 | physical slot | `0=A`、`1=B` |
| 1 | 7 | reserved | 0 |
| 8 | 8 | physical_slot_generation | 非零 |
| 16 | 8 | generation_sequence | 非零 |
| 24 | 8 | bundle_bytes | 非零且不超过相应 policy slot/format ceiling |
| 32 | 32 | bundle_digest | 非零，必须与严格认证结果全等 |

两个 page 分别位于 policy 固定的 non-overlapping range。每次更新只写当前较旧/无效 page：
先构造 canonical full state、递增 `record_generation`、写完整 page，再执行设备 durable flush；
flush 成功是唯一提交点，旧 page 在此之前不得覆盖。恢复分别独立验证两个 page：

- 只有一个有效时使用它；
- 两个有效且 generation 不同时使用唯一较高者；
- 两个有效且 generation 相等时，不论 bytes 相同与否都视为 ambiguous/corrupt；
- 两个都无效、generation/attempt overflow 或 policy identity 不匹配时进入 recovery。

disk formatter 必须至少初始化一个 valid page；“全零代表默认选择 A”是禁止的 fallback。

## 5. A/B 选择与健康提交

选择顺序固定为：

1. 分别验证 A/B，invalid slot 不进入候选集；同一 exact identity 同时出现在 A/B 或 control
   identity 与本次认证结果不全等时，相关路径无效；
2. 用 boot-control 的 LastGood/Candidate/attempt 状态选择，不按裸 sequence 无条件覆盖
   LastGood；control state 不可恢复时进入显式 recovery，而不是猜“较新槽”；
3. Candidate 存在、identity valid 且 `attempts_started < machine ceiling` 时优先；否则只允许
   回退 identity valid 且不同于已耗尽 Candidate 的 LastGood；
4. 在交付 authenticity/source receipt 前，递增 `last_boot_attempt`，若选择 Candidate 再递增
   `candidate_attempts_started`，写入 exact InFlight并按 §4 提交 inactive page。任一计数溢出
   或 flush 失败均不得启动；
5. Candidate 启动后，只有 PM 已 StartCommit、全部 required root 达到 exact health contract、
   persistent store recovery 完成并产生 durable acceptance receipt，才把该 exact identity
   提升为 LastGood并清除 Candidate/InFlight；
6. Candidate 失败只关闭同一 InFlight；attempt 已在启动前计入，失败提交不得重复加一。
   预算耗尽回退原 LastGood。两槽都 invalid 或 LastGood 不可启动时进入 recovery，不从
   FAT/QEMU loader/RAM fallback。

在没有硬件 monotonic counter 的 M1，journal sequence 只能防正常写入路径的意外回退；
离线整盘 replay 仍在已披露边界之外。

## 6. Protected I/O 与运行期更新

启动期 reader/control writer 是 HiveBase 对 exact boot resource 的排他 owner。source lease
形成并关闭 queue/DMA 后，设备才可进入正式 driver lease；normal block namespace 必须从
capacity 中减去/隐藏全部 policy protected ranges，不能只靠服务约定“不去写”。运行期需要
install Candidate、接受 LastGood 或记录失败时，必须先停止新 block 请求，完成 interrupt/DMA
quiesce 与 exact device-lease handback，再由 protected authority执行有界写+flush，之后才能
重新授予 driver。不存在 HiveBase boot queue 与 driver queue 并行存活的旁路。

M1的具体投影算法是`normal_start = max(end(control[0]), end(control[1]), end(slot[A]),
end(slot[B]))`；小于`normal_start`的整个prefix都属于SYSTEM reserved，即使中间没有当前格式对象。
正式driver只经Device v1读取manifest-bound的`normal_start + logical_block_bytes`，再与live config
核对并导出`normal_capacity = physical_capacity - normal_start`。slot/control字节、各range边界和
physical capacity均不进入普通block wire。

Package Store/assembler 可以提交已经 sealed、签名且受 policy 批准的 candidate buffer与
operation id，但不能提交 LBA、key、slot choice 或 control record bytes。HiveBase 只写 policy
选择的 inactive slot，按 bundle→flush→header→flush→control state→flush 完成。普通 VU、VFS、
workspace proxy 与通用 block client 永远无法构造该 operation。

对 D124 adapter，本文所有“flush/barrier”均指协商后的 `VIRTIO_BLK_T_FLUSH` 成功完成；
host cache、write used-ring completion或设备未报错都不能替代它。设备未提供 FLUSH、为 RO、
transport Version 非 2 或 FEATURES_OK 被清除时，本文事务不可在该设备上开始。

## 7. 失败门

必须覆盖 wrong magic/version/algorithm/flags/reserved、slot capacity mismatch、range overflow、
unknown/duplicate roster key id、malformed/weak key、signature mismatch、bundle digest/length/
sequence mismatch、header/bundle torn write、A/B 一真一假/identity alias、candidate attempt
exhaustion、control page CRC/marker/padding/flags 错误、双页同 generation、policy mismatch、
attempt/generation overflow、flush unsupported/失败、DMA quiesce 失败和 protected-range overlap。
任一认证/选择失败不得产生 receipt、`BootGenerationId`、inventory bind、driver lease 或普通
block write authority。
