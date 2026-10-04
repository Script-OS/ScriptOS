## 1. kernel 与固定服务镜像 HPA 不相交契约（PROPOSED；未实施）

- [ ] 1.1 按正式 build profile 生成 kernel ELF/raw 工件，核对全部 `PT_LOAD` 的 `[p_paddr, p_paddr + p_memsz)`、linker BSS/stack 界与固定 service HPA 区间；补出 A/B workspace 和 MM allocator 的实际占用图。
- [ ] 1.2 选定并实现一个完整放置方案，同步 linker、BSS/stack 范围、kernel image 保留区、服务镜像 HPA 常量与 runner loader 地址；不得以只绕过 QEMU overlap 报错作为修复。
- [ ] 1.3 增加由实际 ELF 元数据驱动的冲突回归，覆盖 `PT_LOAD MemSiz` 与 BSS 清零范围；断言 kernel footprint 与每个同时驻留服务/guest 镜像半开区间无交叠。
- [ ] 1.4 使用该方案构建完整 boot/kernel/service 镜像并运行 QEMU retained guest；证明 MM 与 IPC registry 正常到达服务循环、H 依赖的服务链可继续、B workspace/后续镜像保持完整。归档日志与 QueuePFN 等各自 change 所需证据，不授予其他 change 验收。
- [ ] 1.5 OpenSpec strict、引用、限定 diff 与专用 Cargo target 清理。
