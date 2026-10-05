# ByteSource / ByteSink I/O wire v1.0

> 状态：Native ABI v11 的读写 wire 与 shared codec 已固定；匿名通道的生产对象创建、
> CapInvoke 路由、WaitCore 发布、D90 和普通进程互传仍属
> [`c5-stream-terminal-foundation` C1](../../../openspec/changes/c5-stream-terminal-foundation/tasks.md) 的 2.2–2.4。
> 本规格不能单独授权任何进程创建或签发 Byte handle。

本接口使用现有 `HandleType::ByteSource=11` 与 `ByteSink=12`。operation 编号按 target
handle type 隔离，两种 type 的 v1 I/O operation 都是 `1`：Source `Read`，Sink `Write`。
`0xffff_ff00..=0xffff_ffff` 仍只用于 Native meta operation。不存在可从 type tag
推断的对象、权限、生产者或等待源；权限和对象 generation 必须由当前 Process 的
HandleTable 与实际 object authority 共同核对。

| target | operation | required right | 额外 Wait right |
|---|---|---:|---:|
| ByteSource | Read=1 | bit0 Read | bit1 Wait |
| ByteSink | Write=1 | bit0 Write | bit1 Wait |

两个 operation 共用以下唯一寄存器形状：`cap_invoke`，`mode=Blocking`、
`inline_count=2`、`attachment_count=0`、`flags=0`；`a2/a3` deadline 为零，
`a4=caller 当前 AddressSpace 的用户 VA`，`a5=requested bytes`，`a6=0`。
空请求必须 `a4=a5=0`；非空请求必须 `a4!=0` 且 `a4+a5` 不溢出。没有 descriptor、
隐式 Buffer attachment 或第二种 inline 解释。shared 解码器先拒绝错 mode、错数量、
非零保留槽与未知的非 meta I/O operation；已有 meta operation 沿原通用解码和
dispatcher 权限检查。对象权限及实际用户映射由 production gate 复核。

该调用是一次非阻塞 I/O 尝试，`Blocking` 只指内核在同一次 trap 中返回结果，
不表示等待 credit 或输入。实际复制量最多是已收费 channel 容量与当前可读字节/credit，
可小于 `a5`；但 `Write` 必须先用原始 `a5` 与该对象公开的 `AtomicWriteLimit`
判定原子性：原子写的 credit 不足时直接返回 `WouldBlock`，不复制或追加字节；
仅超过上限的大写可以按当前 credit 部分接受。adapter 不能先截短请求再交给
`ByteChannel::write`，从而把小原子写伪装成 partial 成功。解码器不先凭一个尚未
冻结的全局 ring 大小拒绝请求长度。
production adapter 必须在 effect 前校验实际复制区间，写入先 snapshot 用户输入，
读取仅在完整 copyout 成功后消费。失败不消费、不给 credit；用户目标缓冲区的局部写入
不能作为成功结果。`a5` 的长度及地址计算使用 checked arithmetic，未映射或越权的
实际复制区间返回 `InvalidUserBuffer`，不留下 channel effect。

`a0=KernelStatus::Success` 时，`a1..a3` 是以下 typed payload；其他 transport/authority
状态的 `a1..a3` 必须为零。`a3` 始终是这次尝试在同一 channel/WaitCore gate 内观察到的
exact source 或 sink sequence，初始值允许零；它不是第二个 stream 内部计数器。

| `a1` | typed outcome | `a2` | 可出现于 |
|---:|---|---|---|
| 1 | Bytes | `0..=requested`；非空请求须大于零 | Read / Write |
| 2 | WouldBlock | 0；仅非空请求 | Read / Write |
| 3 | EndOfFile | 0；仅非空请求 | Read |
| 4 | BrokenStream | 0；空写也可出现 | Write |

零长度 Read 返回 `Bytes(0)`，不强制观察 EOF。最后一个 writer 关闭且 buffer 读尽后
Read 才返回 EOF；所有 reader 关闭后 Write 返回 BrokenStream，包括零长度写。
已关闭或错代的本地 handle 由 HandleTable 返回 `InvalidHandle`/`StaleHandle`，
不会伪装成 typed EOF/BrokenStream。未知 result tag、方向不符、超请求 count 和
非 Bytes outcome 的非零 `a2` 均由 shared codec 拒绝。

Source readiness 位为 `READABLE=1`、`EOF=2`；Sink 为 `WRITABLE=1`、`BROKEN=2`。
等待仍由唯一 WaitCore 的 `WaitControl` 管理。Read 的 `WouldBlock` 使用
`READABLE|EOF` interest 与返回 sequence；小原子 Write 因 credit 不足时使用
`BROKEN` interest 与返回的 exact sink sequence，避免 `WRITABLE` 已为真时立即空转。
消费字节并增加 credit 时即使 WRITABLE level 不变，producer 也须在同门发布 sink
sequence；reader 全关发布 BROKEN。唤醒后必须重新调用 Read/Write，Ready 不保留 credit。

`DeliveryClass`、`DurabilityClass`、capacity、`AtomicWriteLimit` 与创建权威必须由
后续实际 producer/consumer 共同固定。此 v1 只规定匿名 ByteChannel 所需的 I/O
transport；`Flush`、文件 provider 与 Terminal provider 的结果/持久收据不由本规格冒签。
