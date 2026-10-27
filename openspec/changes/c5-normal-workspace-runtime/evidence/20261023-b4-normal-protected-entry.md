# B4 NORMAL protected entry 检查点（2026-10-23）

M1 machine 已准备两个 local，但原生产入口只发布并进入 SYSTEM。原 formal trap 固定返回被打断的 frame，且把物理 IRQ 当作当前 VM 的 IRQ。前两项已在同日返回边界与路由检查点修正。本片沿原 composite owner 完成预配置 NORMAL 的首次运行：SYSTEM private exchange 成功提交 Frozen 后，在停止点核精确源 frame 和 Frozen memory，发布第二 local、提交本地 G-stage/VMID 与 execution record，并把唯一 HS continuation 写到 NORMAL frame。后续 TIME/STIP 在两侧已进入的记录间选择 resume frame；物理 IRQ 的目标仍由实际 Device lease route 决定。

第一次把 publication 嵌在 `dispatch_exchange` 调用栈内时，原 128KiB HS 栈门拒绝 149296/131072 字节；只把 continuation `sp` 指向 `_stack_top` 仍拒绝 trap 链 148128/131072。最终将 exchange 完成和 publication 分成顺序调用，使 55KiB mailbox 帧在约72KiB publication 帧进入前退出。formal entry 是不返回的终态路径，因此它将后续 HS trap 栈重置到 `_stack_top`；指令级合同必须证明这一点，栈门分别以 `_start` 和 `_boot_kernel_trap_entry` 为根计算。没有提高原 128KiB 栈或物理预算。

实际 generation40 Manifest 上，RV64 formal M1 release ELF 构建成功；`verify-formal-hs-stack.py` 输出 `_start 123536/131072`、`_boot_kernel_trap_entry 100832/131072`，更新后的 `test-formal-hs-stack.py` 14/14 通过。宿主机 HiveBase 单测因 `sbi-rt` 的 RISC-V 寄存器汇编不能为 aarch64 编译，Device authority 定向用例尚未执行。

使用同代签名 raw image 的副本、当前 ELF 与 QEMU virt 单 hart，只读 GDB 断点观察到 `PUBLISH index=0`、随后 `PUBLISH index=1`；随后独立观察到 `boot_kernel_trap_handle` 由 NORMAL frame `0x8029a400` 进入，`workspace=0x100000001`、`scause=0xa`（VS ecall）。日志位于 `/var/folders/gm/lzn3ylzx4lz7mx29lftngdz40000gn/T/scriptos-b4-exchange-entry-yhhjxl1t/` 与 `/var/folders/gm/lzn3ylzx4lz7mx29lftngdz40000gn/T/scriptos-b4-normal-trap-_r8098he/`。这两个观察证明真实 publication 和 NORMAL 取指后 trap；它们不是当前源码的完整 producer receipt，也不证明 NORMAL Foundation 四根 Ready、双侧 TIME/STIP 与物理 IRQ 故障矩阵、peer RPC、D90 或资源退款。

后续只读断点继续观察同一旧代 raw image 与当前 HS ELF 的 NORMAL 前12次 VS ecall：原 private function `0` 一次、绑定查询 `3` 一次、resident exchange `1` 十次；`sepc` 均在 NORMAL 执行地址范围。日志及 GDB 脚本在 `/var/folders/gm/lzn3ylzx4lz7mx29lftngdz40000gn/T/scriptos-b4-normal-progress-oswer7ds/`，测试 raw 副本已删除。该观察只说明 NORMAL 已进入原本地绑定和 resident 初始化进度，不证明四根 Ready；GDB 在第12次陷入退出，未追踪后续状态。

B4 4.1.3 与 4.1、B3 和 M1 保持开放。下一步应沿当前两个已进入 kernel 的原 source/receiver admission 接通 B3 payload、terminal 与 ACK，再对 NORMAL 的 Foundation Ready 做端到端观察。
