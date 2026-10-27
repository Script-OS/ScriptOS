# C1：ByteChannel 与 WaitCore 的单门读写组合

`ByteChannel::write_with_wait` 和 `read_with_wait` 复用既有 ring、WaitCore 与 shared `ByteIoResult`。调用者持有同一 mutation gate；实际字节 effect 前检查所需 WaitCore publication。写入发布 source 数据变化、填满时发布 sink level；读取消费后发布 sink credit，读尽时发布 source level。结果 sequence 从相应 WaitCore source snapshot 取得，不另存计数。wake batch 交还外层调度。copyout 失败不消费字节、不增加 credit，也不推进两端 sequence。最后一个读端关闭销毁自身 WaitSource 并向存活写端发布 `BROKEN`；最后一个写端关闭销毁自身 WaitSource 并向存活读端发布 EOF/剩余可读字节。

同一模块新增定长 generational `ByteChannelArena`：一个槽持有两个 typed object refs、两条 WaitCore source 与一份已收费 ring；WaitCore 先无副作用预留两个不同 source，再提交并发布初始 sink `WRITABLE`。两端都关闭后才能复用该槽，旧 generation 拒绝。该 arena 提供同代对象的 revocation、Wait right/interest 解析和按引用数/WaitCore 预检的关闭入口。HandleTable 增加同一 channel 两个 owned handle 的原子签发及事前双槽预检；槽位不足、不可表示的 raw generation 或不成对的 object refs 均无表修改。创建者政策及容量值仍由生产接线决定。

对抗性复审发现最后 writer 关闭后，sink WaitSource 已销毁，旧 Read helper 会在读取残留字节时错误地向该 sink 发布 credit。现已只在 writer 仍存活时发布 sink，读尽残留后 source 发布 EOF；新增 readiness 事件预览与 host helper 共用同一判断，可供正式 trap 在 effect 前同时预检 WaitCore 和调度器 future wake。正式 runtime 尚未消费此预览，不能把 host wake batch 当作 formal 调度提交。

定向验证：`cargo test -p sos-kernel --lib byte_channel::tests --quiet`，14 passed；`cargo test -p sos-kernel --lib insufficient_pair_capacity_preserves_existing_source_generation_and_state --quiet` 与 `cargo test -p sos-kernel --lib byte_channel_pair_issue_is_atomic --quiet` 各1项通过。新增测试覆盖原子写 credit 不足、失败 copyout、credit 增长而 `WRITABLE` level 不变时 sink sequence 增加、读写结果的精确 sequence、最后引用关闭、pair-source 容量不足无副作用、typed pair 与错代复用、双handle无部分签发，以及正式调度发布所需的批量事件预检。`git diff --check` 通过。

本片只是内核机制入口。受权创建者、生产 HandleTable/CapInvoke 路由与用户 copyin/copyout、D90、资源计费、普通包和 guest 均未接入；C1 2.2–2.4 与 M1 继续开放。

# 双端创建的同门提交补充

`ByteChannelArena::create_owned` 在同一个可变借用中预检两个进程本地槽、创建通道和两个 WaitSource，再同时签发 ByteSource/ByteSink。一个槽的拒绝路径保持 arena 和 WaitCore 未发布；两个槽的成功路径回读两个 typed handle。`cargo test -p sos-kernel --lib byte_channel::tests:: --quiet`：15 passed，0 failed。生产受权调用者、计费、CapInvoke 与 D90 尚未接线。

## 原生产 owner 接线

`ObjectAuthority` 现在唯一持有 `ByteChannelArena`；两端仍共用生产 `WaitCore`。创建入口为显式受权的 `ProcessSelf::CreateByteChannel`（operation 8、right bit 3），既有默认 ProcessSelf rights 不扩张。创建请求无内联参数与描述符，成功同时返回两个 typed handle。生产 profile 复用 480-byte 定长 ring，atomic limit 同容量；每个 canonical `ChargeOwner` 至多占用 4 个活通道。槽的收费归属只存 subject、workspace、package instance，不随 Move、Delegate 或创建进程退出重写；最后两端引用都释放才归还该槽。

`production_runtime_byte.rs` 把 Read/Write/Close 接入原 runtime gate。Write 先复制本次可接受前缀，再更改 ring；Read 成功完成两段 copyout 后才消费。零长度、WouldBlock、EOF 和 BrokenStream 均不访问用户范围。WaitOne/WaitMany 经原 IPC composite 路由到两端 WaitSource。IPC 与 Boot object router 的最终引用释放持有同一个 WaitCore；普通 final-close 与 D90 最终 handle hook 因而可以发布真正的 EOF/BROKEN。formal 在 active trap、Byte I/O 返回前及 resumable idle 入口，从原 WaitCore 的已完成事实投影 Waiting → Ready；不保存第二份待唤醒队列。

实际定向验证：

- `RUST_MIN_STACK=67108864 RUSTFLAGS=-Awarnings cargo test -p sos-kernel --features formal-m1 --lib genuine_byte_channel_creation_move_wait_and_final_close --quiet`：1 passed。实际 genuine runtime 显式受权创建、跨进程 Move、原 IPC WaitOne 注册、`HandleTable::close_all` 经同一 object router 释放最后 sink、原 WaitCore 唤醒投影，以及 source EOF 与精确 sequence=1。此测试只覆盖 D90 的最终 handle hook，不代表物理 Process reclaim 或 guest stdio 已完成。
- 复用 gen131 `system-kernel-receipt.json` 的 pinned nightly、profile、target 与 release argv 增量构建 `sos-kernel-formal-m1`：成功；日志 `/tmp/c1-rv-build.log`。这只证明当前生产适配器的 RV 路径可构建，不替代完整 machine producer 的 source/签名/stack gates。

受权 bootstrap grant、普通包初始 stdio tuple、UART/Terminal 消费者及 guest 互传仍需后续主链闭合，C1 2.2–2.4 保持开放。
