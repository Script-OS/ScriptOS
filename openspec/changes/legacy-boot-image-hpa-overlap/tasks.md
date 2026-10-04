## 1. kernel 与固定服务镜像 HPA 不相交契约（已完成）

- [x] 1.1 按正式 build profile 生成 kernel ELF/raw 工件，核对全部 `PT_LOAD` 的 `[p_paddr, p_paddr + p_memsz)`、linker BSS/stack 界与固定 service HPA 区间；补出 A/B workspace 和 MM allocator 的实际占用图。
- [x] 1.2 选定并实现一个完整放置方案，同步 linker、BSS/stack 范围、kernel image 保留区、服务镜像 HPA 常量与 runner loader 地址；不得以只绕过 QEMU overlap 报错作为修复。
- [x] 1.3 增加由实际 ELF 元数据驱动的冲突回归，覆盖 `PT_LOAD MemSiz` 与 BSS 清零范围；断言 kernel footprint 与每个同时驻留服务/guest 镜像半开区间无交叠。
- [x] 1.4 以同源原 VERIFY 完整断言和 NORMAL B 命令数据面复验布局收口，保全 H 两渠道、B boot/shell/命令、双 workspace SRST 的原始日志；独立的间歇性 B 扇区 2144 根因仍待其原 change 裁定，不代签 formal Native 或 C5。
- [x] 1.5 OpenSpec strict、引用、限定 diff 与专用 Cargo target 清理。
