# 设计边界

当前装配将 kernel 链接在 `0x85000000`，并在 `run.sh` 把 `service-mm`、`service-ipc-reg` 分别装入 `0x85200000`、`0x85400000`。独立 RISC-V release 构建的 `sos-kernel` ELF 可写 `PT_LOAD` 从 `0x8509e000` 到 `0x855e5030`（`MemSiz=0x547030`）；这一范围包含两个服务 HPA。kernel `_start` 在 `rust_main` 前按 `_bss_start.._bss_end` 清零，链接脚本将 `.bss` 和 128 KiB kernel stack 纳入该边界。因此 ELF 装载相交和运行时 BSS 写入是同一个 image placement 冲突的两个阶段表现。

实现必须让 kernel 会读写的完整 image footprint（包括 `PT_LOAD MemSiz`、显式 BSS 清零区、栈及其他保留段）与所有同时驻留的固定镜像区间互不相交；检查使用半开区间与真实链接/装载工件，不能只比较 ELF 文件大小或 flat binary 字节长度。A/B workspace 中的镜像偏移、kernel 物理保留区、MM allocator 起点和 PM/loader 地址表须一起核对。

本项先持有该放置契约和验收。地址重排、kernel 缩减、BSS 搬移或 loader 时序均是候选实现方向；开工前按当前权威内存布局选择一种完整方案，不在提案中把未经证明的单点调整当成修复。不能把 raw loader、移除服务 loader 或跳过服务 bring-up 当作关闭证据。

## Evidence boundary

主线代码当前保留相同的链接基址、BSS 清零机制和 service HPA 常量；独立 release 构建已确认 ELF overlap，但主线 `run.sh` 在 QEMU 前因缺完整 boot 镜像退出。`evidence.md` 中的 QEMU overlap 与服务入口故障均明确来自隔离源码/target 实验。最终关闭需在修正后的实际主线构建工件上证明无重叠，并运行 retained guest 启动链，确认 MM、IPC registry 正常启动且 B workspace / 其他固定镜像未被破坏。
