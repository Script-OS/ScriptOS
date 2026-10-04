# Design: 按 root 窗口隔离中间表

Sv39x4 root 索引包含 GPA[40:30]，下一层包含 GPA[29:21]。两根项指向同一下一层时，整套叶映射在两个 1GiB 窗口共享；没有叶索引冲突，只能证明条目未相互覆盖，不能证明范围隔离。

原组步长32KiB，含16KiB root、4KiB RAM mid和12KiB padding。实施前应重新核实际分配/释放/派生地址和所有调用方，再利用原 owner 预留空间容纳 MMIO 所需表。不要建立新池、全局映射目录或第二份软件翻译状态。RAM root 内的 kernel/cache/ramdisk 无须拆表。

初始化必须清理每张已使用中间表；回收仍按完整组进行。旧 RAM frame map/unmap/grow/shrink 不得误用 MMIO mid。权限与 A/B 偏移保持原约定，页表组容量不能靠减少64组悄悄解决。

验证应直接导入原完整 MMU 模块，在有正确对齐的宿主表内检查 PTE；修复后的断言要求预期映射保留、额外低/高 GPA 别名消失，并核表复用与相邻叶。宿主 walker 不执行 CSR/TLB、VS-stage、guest 或设备访问。RV64构建及已有相关回归另取实际证据，不扩张成正式 C4 多hart或M1启动验收。
