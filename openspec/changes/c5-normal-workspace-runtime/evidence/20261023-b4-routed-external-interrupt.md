# B4 物理 IRQ 目标接线检查点（2026-10-23）

原 formal SEIP 路径以被打断的 workspace 调用 Device claim，并把 VSEIP 写回该 frame。两 VM 共用决策 hart 时，物理中断可以打断 NORMAL，而已激活的 Device lease 属于 SYSTEM；原断言会在硬件 claim 后失败。

现由原 Device lease 的 claim candidate 选出目标 workspace。硬件 claim 前核对所有候选 route 的 Frozen inventory；claim 后的目标必须是原 composite owner 中已进入且 backing 有效的 local execution record。formal trap 同时核实际停止的源 frame，只给目标 record 挂 VSEIP，并将目标 frame 交给现有汇编恢复路径。目标不由寄存器、被打断 VM 或固定 SYSTEM 槽推断。没有新增路由表或中断队列。

增加原 Device authority 定向用例：source=0/pending/no-live 仍拒绝，已激活 route 返回其 workspace，另一个 workspace 的独立 live lease 返回另一个 workspace。宿主机 `cargo test -p hivebase` 在依赖 `sbi-rt` 的 RISC-V 寄存器汇编处无法为 aarch64 目标编译，因此这些用例**尚未运行**，不作为通过证据。

实际 RV64 formal M1 `cargo check` 与 release ELF build 成功；原 `verify-formal-hs-stack.py` 对该 ELF 的指令合同通过，最大 HS 栈路径为 123568/131072 字节。另以同代 raw image 和**路由更改前、返回边界更改后**的 ELF 独立启动 QEMU 35 秒，观察到 HiveBase 安装 private owner 并进入 formal kernel，无串口拒绝；该串口观察不证明本片路由、SYSTEM Ready、IRQ 投递或 NORMAL 运行。

本片不关闭 B4：NORMAL 尚未发布/进入，双侧 TIME/STIP、route IRQ 的真实 guest 观察和 B3 两 kernel RPC 均待后续实施。
