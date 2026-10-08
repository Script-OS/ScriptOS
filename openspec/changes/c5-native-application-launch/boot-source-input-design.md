# F1 2.1.1：机器批准的不可变启动 source 输入

状态：IMPLEMENTED（仅 task 2.1.1）；前置为原 checked Native composition、Action Reference v1、B1 SYSTEM Package/Raw/assembler production。实际 producer、首次/重启 SYSTEM9 与缺 source business Ref 拒绝见[实施证据](evidence/20261008-f1-boot-source-input.md)。完整 F1 2.1、F2、BP1/BP2/BP3 与 M1 仍开放。

## 最小生产边界

由原 packaging checker 从完整、独立批准的 SYSTEM/NoEnvironment checked deployment 导出 SOSWSEL2、原 NativeActionReference、EntryContract 和既有 ResourceLimits。机器输入固定 workspace/generation、assembler 自域、exact source 长度与上述目标；这份数据不产生 AssemblyRevision、PackageInstanceId、ActionHandle 或 LaunchAuthority。源选择先于 assembler root/两 kernel/最终 Manifest，禁止依赖后来的运行 ID。

将选择交给原 assembler StartupData provisioning，并与同一只读 ELF 编译输入核对；原 root image digest 和 final Manifest 批准覆盖全部字段。更改 assembler provisioning 的内部格式时 producer、consumer、原 m1_boot_source 对账同步硬切，不接受旧长度。StartupData 的普通 header、Native ABI、boot 根数量与 authority owner 不变。

来源对象由原 raw offline authoring 在该 assembler 自域建立真实 claim 与固定持久 Ref；Package 内容仍由原 Package 域持有。原 Raw claim/ref/COW 仍经过 global geometry、有限 COW capacity 和 internal claim closure charge 观察；现有 caller binding 没有独立 per-domain quota 字段。Action ResourceLimits 不代替存储费用批准，完整持久闭包/空间准入留 BP2。Ref 仅保留这一不可变启动输入，不建立第二 AssemblyHead 或 source registry，不假定 ObjectId 递归保留整个 Package 闭包。

## 唯一 assembler consumer

原 Entry 先核 sealed ProcessSelf 的 workspace/role 以及选择与只读编译输入一致。静态 workspace_generation:u32 由原编译 profile、sealed StartupData、批准的 root context 全字段对账；DescribeBootContext 只提供 boot_generation:u64，不能代替该静态代际。Entry，复用 acquire_windows、NativeHeap、assembler_prepare/assembler_raw。在恢复和持久化原 preparation 后，用同一 caller-owned scratch 按固定 ObjectId 获取 source，核原 authenticated session/store、持久引用、exact 长度和原 raw content identity。没有包名查找、later Head fallback、自报 authorized bit 或原 composition 的自我重编码认证。

这里交付的是实际 source 读取与固定事实；PreparationHead 保持原 bootstrap catalog 含义。完整 checked composition/LoadPlan、machine scoped launch grant、ordinary MM Prepared 和 Start 交接由原 F1/F2 后续完成；读到 source 或 BootRoot Ready 不等于普通 SYSTEM Ready。

## 资源与验收

prepare 的旧 Head/catalog 与 source 顺序复用同一 scratch；明确选择的 exact 长度按 max(154660, source_bytes) 分配唯一 scratch，并以 ceil(bytes / 32768) 决定实际 heap 控制页和 MM reserve/commit。现有 preparation 是 5 页；完整 256 KiB source 上界是 8 页。mem 的 2 MiB 只是分配器最大上限，不能当已提供容量。原 minimum_startup_memory_usage、root/workspace ceilings 与最终退款同步核对，不能仅套用 raw 256 KiB 上限或无限分配。实际实现保留上界不足、超界、wrong workspace/domain/store/realm、错 ObjectId、截断/长度漂移/未批准目标的拒绝。transferred Raw owner-page 的引用不跨 IPC；caller-owned scratch 独占借用可以跨 Raw IPC，复制完成后才创建 source 语义视图，所有语义视图在 Decommit/Release 前结束，失败进入原 pre-Ready/D90 路径，未知写结果不换 operation 重发。

验收须包含原 producer/codec、真实 SYS assembler Raw 读取和重启恢复、错误输入与原 SYSTEM9 回归。Host 模拟只证明自身范围；不得提前勾完整 F1/F2 或用 read-only 输入事实代签 MM Prepared/普通启动。
