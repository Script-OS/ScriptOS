# 设计边界

既有 `MmioRegisters` 是 VU 对实际寄存器的唯一 adapter；`virtio-mmio-core` 只负责现代 transport 的值与步骤。屏障应该由持有 CPU mapping、DMA backing 和 device 生命周期的 adapter 承担，不能让纯机制 core 推测地址属于普通 RAM 还是 I/O。

实现前完整核对 `block_main` 的 clear/activate、`prepare_request`、`publish_request`、`wait_for_completion`、reset/reactivate 与 MMIO read/write。当前 coherent DMA 的 descriptor/entry→idx、used.idx→used element/status/data 是 R/W 顺序；idx→MMIO notification 还必须包含 I/O successor。优先在现有 adapter 中落实明确的硬件顺序，不新增 authority、manager 或宽泛同步抽象。具体选择集中 MMIO fence 还是窄调用点 fence，应由目标汇编和全部调用点验证收敛。

保留单 in-flight、Staged→Dispatched 先于发布、16-bit free-running idx、exact completion 和 reset-only unknown outcome。不得借修屏障改 feature negotiation、namespace、Buffer custody、状态编码、转移容量或 D90 收尾。

验收记录实际 RV64 target/工具版本及关键指令；若先用预编译 `riscv64gc-unknown-none-elf` 的简化序列，只能证明该序列的 compiler lowering。正式 ScriptOS ELF 与 guest Read/Write/Flush/reset 是独立门；模拟器通常不能直接暴露弱内存序，仍要核对硬件 I/O fence 的集合与位置。

本轮没有实施上述设计。Block post-I/O revalidation 的状态疑点记录在审计 B20：deadline/cancel 的 kernel 仲裁需要计入，不能仅凭错误分支编造成功 Reply 或 RawStore 恢复结果。
