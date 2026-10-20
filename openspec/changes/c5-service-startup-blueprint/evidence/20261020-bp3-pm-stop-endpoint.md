# BP3 PM exact child Stop 入口（局部证据）

本片在原 PM v3 endpoint 增加 operation4 `StopOrdinary`：获机器批准的当前 Assembler 发送 `[launcher_epoch,child_lifecycle_epoch]`，PM 只从原 cache 中选取 `BoundToLauncher(launcher_epoch)` 的精确子项，并使用该项原 Process coordinator 调 Kernel Stop。成功返回 D90 exit 与子 epoch；失败为规范 KernelStatus、零 inline。请求中的 epoch 不可构造 handle，AssemblyManaged 子项不能由此停止。机器 policy 只增加 inline2、零 descriptor/attachment 的 Own/Start 规则。

PM 原 reclaim journal 接受 launcher 的死亡行后，逐项停止其仍未终结的绑定子项。父 completion 的 Confirm 在这些子项已有已知 Stop 结果或自身死亡行之前返回 WouldBlock，因此不能先 Close 父 coordinator 并丢失绑定。`Stop` 成功只代表 D90 发布；子项仍通过原 PM Observe/Read/ACK、Assembler Fetch/Confirm、typed Close 完成持久消费。未知 Stop 结果保留同一原调用及收到的 Reply。

局部验证：shared Stop 请求/回复 codec 2 项、PM cache 绑定/死亡选择 1 项、PM 原 coordinator Stop/Reply 和未知结果保留 2 项、机器 endpoint rule 1 项均通过；PM 的 M1 功能组合 Host check 通过。未包含 Assembler 的 scoped Stop 转发、loader Stop consumer、真实 guest 子树死亡验收。BP3 仍开放。
