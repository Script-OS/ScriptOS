## 1. 原 owner 与映射范围

- [x] 1.1 核对 D28/D44/D50/Task H、旧 MMU、页表组布局、A/B fixture 与 workspace RAM map/unmap 的全部实际接点。
- [x] 1.2 在原页表分组内分离不同 root 窗口的中间表，保持64组容量及完整组分配/释放，确保初始化/复用清理所有实际使用表。
- [x] 1.3 定向验证 A 恒等、B 偏移、cache/clone/ramdisk/MMIO 权限，确认额外跨 root 别名消失；核 RAM map/unmap 和相邻叶不影响 MMIO。

## 2. 原路径验证与交付

- [x] 2.1 核页表组耗尽/释放/复用，运行 RV64 构建与已有相关回归，记录实际覆盖；宿主 PTE 检查不得冒充硬件翻译或 guest 隔离验收。
- [x] 2.2 更新本项实施证据并运行 OpenSpec strict，确认未混入正式 Device/C4、C5、散帧前缀或其它 agent 改动，清理本项专属编译产物。
