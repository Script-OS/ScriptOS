# M1 双 VM boot source v2.0

> 状态：B1 线级规格，已有 shared 无权威 source/slot/control codec，**尚无生产
> producer/consumer 或运行验收**。本格式只供 D139 的一台
> SYSTEM VM 与一台预配置 normal VM 使用。旧 [boot slot v1.1](boot-slot-v1.1.md) 的
> 十一 root 健康解释不能用于本格式；实施时须以新 machine generation 硬切，不能在同一
> header 下尝试 v1 fallback。每个 VM 内的 canonical root/object 编码仍使用
> [BootBundle v1.1](boot-bundle-v1.1.md)，其 parser 不因此取得签名或启动权威。

## 1. 唯一选择与信任边界

每个 A/B 物理槽只放一份 M1 source；一个 source 按固定顺序包含 SYSTEM 和 normal
两份完整 BootBundle。槽签名覆盖整个 source 的 domain-separated digest，boot-control
的 LastGood/Candidate/InFlight 身份只指向这份完整 source。选择、回滚和 boot attempt
不能分别为两 VM 取槽：SYSTEM 来自 A、normal 来自 B 的组合没有合法身份。

新 machine-policy digest 必须在原 machine generation preimage 中绑定
`M1BootTopologyPolicyProfile::policy_digest()`、两个 workspace identity、两份稳定
kernel revision、各自 root/内存画像、受限 raw caller-domain roster，以及实际 protected
slot/resource 上限。slot/source 中随版本变化的 generation sequence、local bundle digest
和 source digest 不进入稳定 machine-policy digest；它们由本次签名槽核 exact 值。
磁盘自报的 workspace ID、topology digest 或签名 key ID 都不得扩张 machine policy。

M1 topology policy 摘要域为 `ScriptOS M1BootTopologyPolicy v2\0`。摘要先按 SYSTEM、
normal 顺序纳入 VM kind、稳定 kernel revision、各自 root-set policy digest、角色数量
与角色 byte；再纳入 raw caller binding 数量 `9:u32-le`，并按固定的
SYSTEM Package、Identity、Credential、assembler、Audit，normal assembler、Audit、
VFS、Environment 顺序，对每项编码 `caller:u8 || domain:u64-le || operation_mask:u16-le`。
caller byte 为 `1..=9`；每个 domain 必须是不同的合法非零 caller domain，每个 mask
非零且只包含 raw-store 当前十个 operation 的位。这个顺序仅是机器策略摘要的 canonical
编码，不是运行时 role 索引；具体 domain 号和允许的 operation 子集由机器画像批准。
该值层合同本身不铸造服务身份、raw handle 或 Receive 授权，生产 consumer 必须核对真实
主体和 grant。

启动选择顺序仍为：HiveBase 验当前 machine policy/resource 与 trust roster，认证完整
slot header，按控制页 durable 提交本次 InFlight，再在已验证的受保护槽范围读 exact
source、重算 source 与两份 local digest，并验证两份 bundle 的 canonical layout 和
同一 generation sequence。随后在**任何 boot 设备授予 SYSTEM block driver 之前**，
完成两份 kernel plan/bytes 的 machine-policy 比对和物化所需字节的有界 immutable source
lease。SYSTEM 先启动；normal 可延后启动，但不得重新读取已交设备或从普通包补 seed。
HiveBase 不解释普通 root 权限和服务 DAG；每个 kernel 只能用自己的私有 handoff 核对
本地 bundle、M1 角色/画像、初始 grants、Foundation/seed Ready 与失败边界。

## 2. Slot v2 header 与 control

槽仍有 4096-byte header block，source 固定从槽内 offset 4096 开始。v2 header 沿用
v1 的 256-byte 字段位置、Ed25519 strict signature over `[0,128)`、reserved/zero
规则、A/B 写入与 Flush 顺序，但作以下**成组**更换：

| offset | bytes | v2 字段 | 唯一规则 |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSSLOT2` |
| 8 | 2 | version | `2` |
| 32 | 8 | generation_sequence | 非零，等于 source 和两份 local bundle |
| 40 | 8 | source_offset | `4096` |
| 48 | 8 | source_bytes | exact source 长度，checked end 不越机器批准的 slot |
| 96 | 32 | source_digest | 下述 v2 digest，非零 |

其它字段、物理槽代际、签名 key 和零保留区位置与 v1 header 一致。v2 不以
`BootBundle v1` digest domain 签整个 source。exact source digest 为：

```text
BLAKE3-256("ScriptOS M1BootSource v2\0" || source_bytes:u64-le || exact_source_bytes)
```

boot-control 保留原两个 4096-byte 页及 64-byte slot identity 布局、CRC、commit marker、
LastGood/Candidate/InFlight 原操作语义，但 magic/version 硬切为 `SOSBCTL2`/`2`；
identity 的 bytes/digest 在 v2 下始终表示**完整 source**。其长度上界由 v2 格式上界
与 machine slot 共同收窄，不能继续以单 bundle 的 64 MiB ceiling 判断，也不能把
v1 control identity 指向 v2 slot。control 中的 machine-policy epoch/digest 必须等于
本代新 policy，任何旧 control/slot 混合均在副作用前拒绝。
shared codec 在 slot header、control identity 和 source parser 复用同一个最大 source
长度 `2 × MAX_BOOT_BUNDLE_BYTES + 8191`，并在 slot/control 的 machine-supplied
容量内检查 `4096 + source_bytes`；最短完整 source 必须至少有 4096-byte envelope
header。control 页仍只提供 CRC/commit marker 完整性，不能代替签名槽、当前机器策略
或启动 attempt 的私有授权。两页恢复选择必须先用当前 machine-policy epoch/digest
和 Candidate attempt ceiling 逐页过滤，再在可接受页中选唯一最高 record generation；
较新的旧策略页不得遮蔽较旧的当前策略页；同策略同代际双页仍拒绝。shared 的
`select_for_policy` 只执行此数据过滤与选择，参数须来自已准入的机器策略，不能由
控制页自报。

## 3. Source v2 canonical bytes

全部整数 little-endian。source 恰为 header、zero padding、SYSTEM bundle、zero padding、
normal bundle；无其它条目或尾部。header 192 bytes；SYSTEM 起点固定 4096，normal
起点为 SYSTEM bundle exact end 向上对齐到 4096，source exact end 是 normal bundle
exact end。两份 bundle 各自不超过其 v1 64 MiB 格式上限；总长度经 checked arithmetic
且必须装进**本机器**的 protected slot。现有 QEMU profile 每槽只有 32 MiB，producer
须按两份真实 ELF/plan 总量预检，不能把格式上界当作已通过的资源预算。

| offset | bytes | 字段 | v2 规则 |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSM1SRC` |
| 8 | 2 | version | `2` |
| 10 | 2 | header_bytes | `192` |
| 12 | 4 | flags | `0` |
| 16 | 8 | source_bytes | 等于收到的 exact slice 长度 |
| 24 | 8 | generation_sequence | 非零，与签名槽相等 |
| 32 | 32 | topology_policy_digest | 等于本代 machine-approved M1 topology digest，非零 |
| 64 | 8 | system_workspace_id | 等于本代 SYSTEM profile 的 exact ID，非零 |
| 72 | 8 | normal_workspace_id | 等于本代 normal profile 的 exact ID，非零且不同 |
| 80 | 8 | system_offset | `4096` |
| 88 | 8 | system_bytes | exact SYSTEM BootBundle 长度，非零 |
| 96 | 32 | system_digest | BootBundle v1 domain-separated digest，非零 |
| 128 | 8 | normal_offset | `align_up(system_offset + system_bytes, 4096)` |
| 136 | 8 | normal_bytes | exact normal BootBundle 长度，非零 |
| 144 | 32 | normal_digest | BootBundle v1 domain-separated digest，非零 |
| 176 | 16 | reserved | 全零 |

`[192,4096)` 与两 bundle 间隙全部为零；任何溢出、重叠、别名、非 canonical
padding、隐藏尾部、未知 flags/version、零 digest、重复 workspace ID 或 digest 不符
均拒绝整个 source。两份 local bundle 各自必须通过原 strict parser 的唯一 PM genesis、
唯一 kernel pair、对象/依赖/序号检查；同一 role ID 在不同 VM 的局部命名空间可重复，
但不能借表索引跨 VM 引用对象或依赖。source 顶层的 VM 顺序和 workspace ID 还须由
签名 machine profile 逐项核对，不能以等值 digest 代替 VM kind/身份检查。

## 4. 消费与 lease 闭包

HiveBase 仅在**完整 source**验签、digest、两 bundle canonical、machine topology
及两份 kernel plan/bytes 比对成功后，铸造 attempt/slot/source digest 绑定的私有
authenticity 与 source lease facts。该 source 由 HiveBase 唯一持有，普通 VU 不可映射，
DMA 已 quiesce，且两个带 VM kind、workspace ID、local digest/bounds 的只读借用都指向
同一已认证不可变字节；任何普通 IPC 中的同值结构都不是 lease。一个 VM 的 resident
回执不能撤销另一 VM 尚未使用的来源。v1 的 `CommitMaterialized` 将**整份** source
物理关闭并与唯一 `InventoryFrozen` 联合提交，不能直接复用作 M1 的本地 terminal。
M1 **成功**的本地 resident terminal 在同一个不可失败提交中只关闭该 VM 的 source
aperture/借用、撤销该 VM 的 G-stage 映射并完成 fence，同时提交该 VM 的
`Bound -> Frozen` 和 exact local release ack；不 scrub/释放 HiveBase 仍持有的父 backing。
该 VM 只有收到本地 release ack 与 Frozen 双收据并核对 resident、VM kind、workspace
ID、local digest 后才能推进 `RootsMaterialized`、交 PM。SYSTEM 的 PM 不等待 normal 物化。
**失败**的本地 cleanup terminal 先以原 rollback receipt 证明本地页/authority 已关闭，
再取得 local rollback ack 与 `BootInventoryFailedReceipt`；它只清理该 VM 的 ledger，
不得进入 Frozen、`RootsMaterialized` 或 PM handoff。
每个本地借用以 `(boot_attempt, physical_slot_generation, source_lease_epoch,
source_digest, VM kind, workspace ID, local offset, local bytes, local digest)` 为不可混用的
身份；父 lease 只由 HiveBase 保管。每个 VM 的状态从 `Unused` 至多一次进入 `Borrowed`，
再由对应 kernel 的 exact success 或 rollback closure 进入带结果的 `Closed`。整代启动
失败时，尚为 `Unused` 的 normal 借用由 HiveBase 在原 attempt 失败清理中关闭；这只
产生 unused-abort 的父 source 清理事实，不产生本地 Frozen、`RootsMaterialized`、
`BootInventoryFailedReceipt` 或伪 kernel 回执。父 lease 仅在两项均到达各自合法终态、
全部 reader 和 DMA 均已关闭后
才物理释放或 scrub；此动作不补造第二份本地 Frozen。local terminal 的幂等键至少
包含上述借用身份、本地 BootGenerationId、exact resident `operation_digest` 与 root-set
digest，或 exact rollback digest 与零 root-set 字段；父释放另以 attempt/source epoch/
outer digest 和两项 typed local closure
digest 为幂等键。同值重试查询原 outcome，不产生第二借用或第二次释放。
中途失败必须保留唯一回收 owner，并按原 attempt/epoch/VM kind/local digest 继续或
fail-stop；不能重新读盘补造 normal 回执或以 SYSTEM 的回执释放 normal 字节。

SoS 两个 kernel 各自铸造本地 BootGenerationId，绑定 machine topology、workspace
identity、outer source 与 local bundle digest、source epoch。仅前三项 PM/MM/Audit 属
Foundation health closure；其余固定 seed 的预封 StartPermit 必须在本地 Audit collecting
Ready 后按 machine 依赖消费。seed 死亡停止对应就绪/上层图，不写 Foundation root 死亡；
普通 package launch 不得构造 seed。具体 owner 表、grants、Ready/D90 与双 VM 内存
预检是 B1 2.3 的生产 consumer 门，本规格本身不声称通过。

Candidate 只有在**同一 source identity** 的 SYSTEM/normal 两套本地成功 closure、
两侧 machine-required Foundation 与固定 seed Ready、原持久 store recovery 完成且 durable
boot acceptance receipt 提交后才可提升 LastGood。单侧 `Frozen`、SYSTEM FoundationReady、
父 source 释放、或某个 loader 的配置 `last-usable` 均不能单独提升；失败仍按原 InFlight/
attempt 处理。B1 生产 consumer 须将 exact required Ready 集合与持久验收点实现并验证，
不得沿用旧十一 root mask 的健康解释。

## 5. 实施与拒绝语料

同一代 producer/consumer 必须同时切换 machine-policy preimage、slot/control/source
parser 与签名器、A/B 选择、boot source buffer/lease、两 kernel handoff 和本地分类消费。
先以无权威 codec/negative corpus 验证错版本、旧 v1 十一 root header、混搭 A/B、
错 topology/ID/序号、交换两 bundle、单份损坏、长度/算术/零 padding、超机器 slot、
重复借用或提前释放；再以真实工件和故障点证明同一源两 VM 的 owner/资源闭包。
编码和 host 验证不能代替签名 raw、两 kernel、guest Ready 或同盘重启。
