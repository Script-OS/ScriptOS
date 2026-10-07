# 原 B1：实际双 Native source 容量缺口

2026-10-07，基线 `8c4351ed2f7c3619e8b85835bc61627dbaeb0163`。属于原 2.2／2.2-local-compile-producer 的真实工件资源对账；与 runtime 存储和物理准入分开处理。

## 实际观察

当前源码构建十三个 Native roots，原九／四 owner 与必要启动内存检查通过。两个真实 `sos-kernel-formal-m1` ELF 分别 2,521,888／2,504,808 B；原 ELF converter 得到的 KernelImageBytes 为 26,816,512／26,804,224 B。两个 local bundles 合成 source 为 **56,828,032 B**；加原 4,096 B slot header，至少需要 **56,832,128 B**，比正式 33,554,432 B slot 超出 **23,277,696 B**。原 encoder 准确返回 `SourceCapacityExceeded`。

两 ELF 的 `.data`／`.bss` 共处一个非空 RW PT_LOAD；p_filesz／p_memsz 分别为 10,864／25,051,136 和 6,144／25,047,040 B。`FORMAL_RUNTIME_STORAGE` 均为 25,030,656 B。原 page-template converter 对非空 segment 保留整个页对齐 memory span；只有纯空源 RW segment 才使用既有 `ZeroedPrivate`。零填充因当前 ELF 分段占据 source 字节，不能据此说容量门有 bug。

## 分开处理

1. **原 source 容量**：核正式 linker 能否将纯 BSS 表达为原 `ZeroedPrivate` 的独立 segment，保持同一虚拟地址、完整存储大小、初始化语义、sealed RELA/GOT/entry 与权限；按真实两 ELF、原 converter、全部映射和最终 source 回归。静态 census 估计可从两 image 移除 50,077,696 B，但尚未构建／验收，不能把估算当作正式 32 MiB 已通过。
2. **原 runtime／物理准入**：即使 source 不携带零字节，实际两侧存储和 backing 仍必须计账并准入。沿原 2.3-resource-startup／完整资源 freeze 核 kernel/roots/MM/reserves；本次不缩 owner、扩大 quota 或代签 physical freeze。

当前组合 API 使用显式测试 64 MiB slot 几何作有限正控，保留正式 32 MiB 拒绝。此测试没有实际 RawStore namespace、protected WRITE/FLUSH、publication、handoff 或 guest，不改变 QEMU 的 BOOT_SLOTS。完整 2.2、2.2-local-compile-producer、2.3、2.3.4、2.5 与 M1 保持开放。实际输入／回执、失败和静态 census 见[组合记录](20261007-b1-joint-native-source.md)。

## 后续 source 修复

独立 `2.2-joint-native-source-capacity` 已用正式 linker 的纯 BSS segment 复用原 ZeroedPrivate。两实际新 ELF 的全部 alloc section 地址／大小／权限／源字节与上述原输入完全相同；两 image 为1777664／1765376 B，真实组合 source6750400 B＋header4096 B，在原32MiB槽通过。具体输入、23项控制、库回归和有限边界见[容量修复记录](20261007-b1-bss-source-capacity.md)。本节保留上述历史失败，不把源字节减量当成 runtime backing 释放；第2项物理准入、完整nested stack和full resource freeze继续开放。
