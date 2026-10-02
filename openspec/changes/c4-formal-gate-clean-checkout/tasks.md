## 1. 工具交付闭环

- [x] 1.1 审核两份 sort 工具的上界、symbol 分类及源码指纹，纳入版本控制；不得顺带加入 agent 配置目录。
- [x] 1.2 在隔离文件树运行五项 Python 单测及当前真实 sort 图输入；坏指纹、未知类型和无证明递归均被拒绝（见 evidence.md）。
- [x] 1.3 从同一干净检出执行正式 ABI 门，记录 commit/工具链/命令/RC/ELF/profile/raw 身份；结果与 canonical kernel/boot/profile/raw 完全一致，tracked tree clean。详细证据见 [evidence.md](evidence.md) 与 C4 执行记录。
