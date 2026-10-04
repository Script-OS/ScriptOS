# Design: 按 root 窗口隔离中间表

Sv39x4 root 索引包含 GPA[40:30]，下一层包含 GPA[29:21]。两根项指向同一下一层时，整套叶映射在两个 1GiB 窗口共享；没有叶索引冲突，只能证明条目未相互覆盖，不能证明范围隔离。

组步长保持32KiB：16KiB root、4KiB RAM mid、4KiB MMIO mid、8KiB padding。`pt_alloc` 仍返回 `(root, root+0x4000)`，后者是 RAM mid；`build_mmio_map` 在同组的 `mid+0x1000` 写 MMIO 叶。`pt_free` 仍按 root 释放整组，64组容量不变。没有新池、全局映射目录或第二份软件翻译状态。RAM root 内的 kernel/cache/ramdisk 继续共享原 RAM mid。

`build_identity_map` 和 `build_offset_map` 在新建或复用组时清理 root 与两张中间表，随后分别追加 RAM 和 MMIO 叶。旧 RAM frame map/unmap/grow/shrink 始终从 `root+PT_GROUP_MID_OFF` 派生 RAM mid。权限与 A/B 偏移保持原约定。

验证应直接导入原完整 MMU 模块，在有正确对齐的宿主表内检查 PTE；修复后的断言要求预期映射保留、额外低/高 GPA 别名消失，并核表复用与相邻叶。宿主 walker 不执行 CSR/TLB、VS-stage、guest 或设备访问。RV64构建及已有相关回归另取实际证据，不扩张成正式 C4 多hart或M1启动验收。
