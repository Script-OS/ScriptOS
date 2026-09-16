# WorkspaceMemoryGateway v4.0

> Versioned normative specification。HiveBase 与受信 SoS 内核之间的私有工作空间内存事务；
> 不属于 Native KernelABIRevision，也不授予 Native caller 内存释放权限。
> 状态/关闭顺序依 [D122](../../decisions/D122-native-runtime-heap.md) 与
> [memory-service](../../architecture/system-services/memory-service.md) 的 commitment 和 H4 契约。
> 唯一 wire source：`crates/shared/src/workspace_memory_gateway.rs`。

## 权限与提交

请求沿原私有 handoff 页发送。HiveBase 必须先核对当前 stopped workspace、原 hgatp owner、
InventoryFrozen 和 bound generation；页面 digest 只验证完整性，不代替这些授权。
workspace quota、extent lease、resident bitmap 与 operation 终态来自原 HS journal。
调用者不能用 receipt 铸造 quota，也不能以 payload 中的 GPA 或计数选择待释放 backing。

`Release` 使用原 Committed operation 的完整请求作为 exact key。PreserveCommit 的 Release
只选择该 source 当前仍拥有的页，owner tag 为原 operation slot + 1；已经转移给其它 source
的页（包括后来 recommit 的页）不受影响。VirtualReserve 仍关闭原 range 与 guards。
参数漂移、部分 range、跨 generation/workspace/object/mapping、Prepared 或 Aborted operation
均不能 Release。SoS 必须在 Release 前完成完整 VS PTE、fault、attachment、TLB 和共享借用
关闭；否则保持原关闭事务，不得发送 Release。

`Decommit` 是 method tag 3，沿用完整 request 布局，但使用新的 operation_id，并固定
object、mapping 与 exact 4KiB-aligned range；range 可以跨多个 source。Prepare
必须在同一串行 owner 锁内验证请求覆盖范围的每一页都由 Committed Preserve source 拥有，
且 source 的 mapping/workspace/object/generation 全等；存在 pending decommit overlap、
非 Committed source、缺页或 ledger 不一致时整体拒绝。该范围锁同时拒绝其中页的
Materialize，以及实际 owner 页与之重叠的源 Release。Prepare 成功只发布 `Prepared` 与锁，
不清零数据、不撤销 backing。

Decommit Commit 是该 decommit 的完成终态，先完成全范围数据面清零/返还，再发布
`Committed`；跨多个 source 时按各页当前 owner 处理，不能清除其它仍有 owner 的页。
SoS 必须在 Decommit Commit 前完成完整 VS PTE、fault、attachment、TLB 和共享借用关闭。
被影响 source 在不再拥有任何页后发布 `Released`；Decommit 自身保留 `Committed` 终态。
Decommit Abort 只解锁并发布 `Aborted`，不触碰数据面、resident 或 commitment。Prepare/
Commit/Abort/Observe 是 Decommit 唯一允许的 action，Materialize/Release 以及 Released
状态均拒绝。重放已 Committed 的 Decommit 只返回原终态，不再次清零、返还、扣账或改变
后来 recommit 的 source。

上述关闭必须覆盖 all-hart TLB、fault/install、resident/lifecycle attachment 和 device/DMA/
share 借用。等待和未知结果期间保留原关闭事务，禁止安装、重新暴露或复用范围。该权限
来自内核完成的关闭事实，不来自 MM 的“空页”布尔值。

HiveBase 先检查整个请求范围的原 lease、owner ledger、G-stage 和最终额度减法，全部通过后才提交。
同一 extent 中其它 operation 的 range 必须保留。没有剩余 resident 时，先撤销该 G-stage
leaf 并 fence；有其它 resident 时保留 leaf，只清零本次关闭的 4KiB range。最后一个 owner tag
清除前先完成整个 2MiB extent 的 scrub，再归还原 move-only workspace lease。随后才减少
Preserve/resident 额度；Release 发布 Released，Decommit 发布 Committed，并终结已无 owner
的 source。VirtualReserve 必须等同对象/
mapping 的所有 Preserve operation 已 Aborted/Released、没有 Prepared Decommit 且无剩余
extent，才减少 virtual 额度并发布 Released。

此 HS 提交在同一序列化 owner 内完成，不跨可恢复的设备 I/O。可失败检查全部位于提交前；
提交期间违反内部不变量必须 fail-stop，不能返回部分成功。回复丢失时，重复 Release 或
Observe 返回同一 Released 事实，不再次清零、归还新 lease 或扣账。Released 的 Prepare/
Commit/Abort/Materialize 必须拒绝，object slot/mapping id 再用于 VirtualReserve 时必须
推进相应 generation/epoch。原有 bounded journal 保留终态；容量不足拒绝新 Prepare，
不覆盖旧 operation。终态 ACK 与回收窗另随上下层恢复事务闭合，v4 没有新增 ACK opcode。
未来的 ACK 只能确认同一 operation 的终态；原 journal slot 还必须在没有任何页引用后
才可复用。owner tag 为原 Preserve operation slot + 1，Decommit 自身不持有页 owner。

## 编码

小端，单页4096 bytes；header128、body144、canonical272 bytes。所有未列出字节必须为零。
不接受旧 magic/version，也不做兼容协商。

| offset | bytes | 字段 |
|---|---:|---|
| 0 | 8 | ASCII `SOSWMG04` |
| 8 | 2 | version=4 |
| 10 | 2 | header bytes=128 |
| 12 | 2 | body bytes=144 |
| 14 | 2 | MBZ |
| 16 | 2 | 原 ResidentGatewayOwner：SoS 请求 / HiveBase 回复 |
| 18 | 2 | action：Prepare=1、Commit=2、Abort=3、Observe=4、Materialize=5、Release=6 |
| 20 | 2 | 原 ResidentGatewayStatus |
| 22 | 2 | state：请求/错误为0；Prepared=1、Committed=2、Aborted=3、Released=4 |
| 24 | 8 | MBZ |
| 32 | 32 | correlation：请求为0，回复等于请求 message digest |
| 64 | 32 | message digest |
| 96 | 32 | MBZ |
| 128 | 8 | 原 operation_id |
| 136 | 8 | machine_policy_epoch |
| 144 | 8 | boot_generation |
| 152 | 8 | logical_workspace_id |
| 160 | 8 | logical_workspace_generation，高32位MBZ |
| 168 | 8 | 原 WorkspaceResourceIdentity packed |
| 176 | 8 | MemoryObject slot低32位 / generation高32位 |
| 184 | 8 | MappingId |
| 192 | 8 | MappingEpoch |
| 200 | 8 | base_page |
| 208 | 8 | page_count，非零 |
| 216 | 8 | guard_low_pages，仅 VirtualReserve |
| 224 | 8 | guard_high_pages，仅 VirtualReserve |
| 232 | 8 | method：VirtualReserve=1、PreserveCommit=2、Decommit=3 |
| 240 | 8 | page_index，仅 Materialize |
| 248 | 8 | materialized GPA，仅成功 Materialize |
| 256 | 8 | exact lease epoch，仅成功 Materialize |
| 264 | 3832 | MBZ |

message digest 为 BLAKE3(`ScriptOS WorkspaceMemoryGatewayPage v4\0` || 完整4096-byte页面)，
其中64..96的 message 字段按全零计算。correlation 参与回复 digest。标识/代际、页范围和
guard 加法须验证非零约束及溢出；workspace identity 必须经原 packed decoder。

Materialize 只接受 PreserveCommit、原范围内的 page_index；成功必须为 Committed 并带
对齐 GPA 与非零 lease epoch，GPA 在原64个2MiB runtime resident window内。其它 action
的 page_index、GPA、lease epoch均为零。

请求必须是 SoS/Request/state0/correlation0。回复必须是 HiveBase/非Request，correlation
非零。错误回复不带 state 或 resident。Success 的 action/state 组合严格如下：

| action | 允许的成功 state |
|---|---|
| Prepare | Prepared / Committed / Aborted（原请求重放） |
| Commit | Committed |
| Abort | Aborted |
| Observe | Prepared / Committed / Aborted / Released |
| Materialize | Committed，且带完整 resident |
| Release | Released |

Decommit 的 Success 矩阵单独收窄为：Prepare → Prepared/Committed/Aborted；Commit →
Committed；Abort → Aborted；Observe → Prepared/Committed/Aborted。它不接受 Released，
也不接受 Materialize 或 Release。其 range 是请求中的完整 exact range；不存在独立的
page_index、GPA 或 resident 字段。

Native ABI9 的 MemoryControl op7 接受原 Prepare/Commit/Abort/Observe，并公开
`MemoryControlAnonymousMethod::Decommit=3`；descriptor 仍固定 15 words，观察仍固定 3 words，
word2 使用 state:u8、reserved:u8、refunded_resident_pages:u32、rejection:u16。
Release/Materialize 仍不得通过该 descriptor 编码或解码，Released 不得编码成三态结果。
SoS 的私有 HS exchange 可以观察 Released，不能把它冒充 Native 的 Aborted 或成功安装。
ABI9 是 hard cut；ABI8 请求不重放、不退款，也不保留兼容 decoder。HS 层当前具备
Decommit/Release 能力，但 live kernel/MM 调用接线仍未完成；本规范不宣称端到端 fault、
关闭和回收链已经运行。
