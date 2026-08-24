# Protected boot slot v1

> 状态：**versioned normative specification**。本文固定 M1 raw store 的 A/B boot slot
> 外层认证、写入顺序和选择边界；内层 `BootServiceSet` 见
> [`boot-bundle-v1.md`](boot-bundle-v1.md)。

唯一 Rust wire/strict-verification mechanism source 为 `crates/shared/src/boot_slot.rs`；
`boot-auth` feature 只由 HiveBase machine-trust consumer 启用。是否信任哪组 key、当前
boot attempt/slot range/trust-policy epoch 与 boot-control journal 仍属于 HiveBase authority，
不因 pure verifier 位于 shared crate 而下放。

## 1. 威胁与能力边界

v1 使用 HiveBase machine generation 内嵌 trust roster 中的 Ed25519 public key 对每个 slot
独立认证。磁盘提供的 public key、key id、sequence、digest 或 selector 都不是 trust
anchor。HiveBase 必须用 roster 中 exact key 执行 strict Ed25519 verification，随后重算
内层 bundle BLAKE3-256，才能签发 `BootBundleAuthenticityReceipt`。

M1 QEMU 没有 TPM/secure element/硬件单调计数器。因此 v1 明确提供：

- 对未持有 signing key 的磁盘篡改、伪造和 torn write 的检测；
- SYSTEM-reserved boot-control journal 对 accidental rollback/boot-loop 的 durable
  best-effort 防护；
- **不承诺**抵抗攻击者把整块磁盘（slot + boot-control journal）回滚到一份旧但合法签名
  的快照。硬件 anti-rollback 只有接入 platform monotonic counter 后才能标为安全不变量。

任何实现或 UI 都必须如实报告 `SignedIntegrity + PersistentRollbackFloor`，不得显示
`HardwareAntiRollback`。

## 2. 物理槽与写入事务

- raw store 为 boot 保留两个等长、用户不可见且普通 block data plane 不可写的 A/B slot；
  exact LBA/range 来自 machine/raw-store layout，不由 workspace quota 或 bundle 自报。
- 每槽 offset 0 是 4096-byte header block，内层 bundle 固定从 offset 4096 开始。header
  声明的 `slot_bytes` 必须等于 boot reader 当前 exact protected range；bundle 必须完整落在
  该 range，checked end 不越界。
- 更新只写 inactive slot：先写 bundle 与 zero padding并 flush/barrier；再一次写完整 header
  block 并 flush/barrier；最后 append boot-control candidate record 并 flush。header torn、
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
- `source_lease_epoch` 不在 slot header 中，也不能由磁盘选择；它由 HiveBase 当前 boot
  handoff authority 对每次 buffer lease 单调铸造，并随 `BootBundleSourceLeaseReceipt` 私下
  交给 SoS。相同 slot generation/digest 的重新读取仍必须得到新 epoch，旧 resident/
  rollback receipt 不能释放新租约；SoS rollback 后也必须保留已消费 epoch 高水位并拒绝
  相同或更小 epoch 再次进入 generation transaction。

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
| 96 | 32 | bundle_digest | Boot bundle v1 domain-separated BLAKE3-256 |
| 128 | 64 | signature | Ed25519 signature over exact bytes `[0,128)` |
| 192 | 64 | reserved | 全零 |

signature 覆盖 magic/version/algorithm、exact physical slot generation、generation sequence、
slot/bundle bounds、key id 和 bundle digest。使用 `verify_strict`，拒绝 malformed/weak key、
non-canonical signature 和 unknown algorithm；v1 不协商或 fallback 到其它算法。

`signing_key_id` 只做 roster lookup。一个 trust roster 内 key id 必须唯一，roster 本身有
nonzero `trust_policy_epoch`，并属于 HiveBase machine generation。key rotation 使用新 machine
generation 的 overlap roster；disk 不能通过携带新 public key 自行扩张 roster。

## 4. A/B 选择与健康提交

boot-control journal 至少记录 `record_generation`、candidate slot/generation/sequence、
last-good slot/generation/sequence、attempt budget 与 CRC/durable commit marker。具体 journal
record 编码随 persistent raw-store superblock 一并固定；在此之前不得接 production selector。

选择顺序固定为：

1. 分别验证 A/B，invalid slot 不进入候选集；
2. 用 boot-control journal 的 last-good/candidate/attempt 状态选择，不按裸 sequence 无条件
   覆盖 last-good；journal 不可恢复时进入显式 recovery，而不是猜“较新槽”；
3. candidate 启动后，只有 PM 已 StartCommit、全部 required root 达到 exact health contract、
   persistent store recovery 完成并产生 durable acceptance receipt，才 append 新 last-good；
4. candidate 失败原子增加 attempt 事实；预算耗尽回退原 last-good。两槽都 invalid 或
   last-good 不可启动时进入 recovery，不从 FAT/QEMU loader/RAM fallback。

在没有硬件 monotonic counter 的 M1，journal sequence 只能防正常写入路径的意外回退；
离线整盘 replay 仍在已披露边界之外。

## 5. 失败门

必须覆盖 wrong magic/version/algorithm/flags/reserved、slot capacity mismatch、range overflow、
unknown/duplicate roster key id、malformed/weak key、signature mismatch、bundle digest/length/
sequence mismatch、header/bundle torn write、A/B 一真一假、candidate attempt exhaustion 和
journal corruption。任一认证/选择失败不得产生 receipt、`BootGenerationId`、inventory bind、
driver lease 或普通 block write authority。
