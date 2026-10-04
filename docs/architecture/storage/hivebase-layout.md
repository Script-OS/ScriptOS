# 存储与同步底座：lore（原 §2.3）

> **M1落地（D139）**：本地VFS使用路径复制B+树、内联短内容和有界extent，在线随机写只处理修改单元；FastCDC/packing是不可变导入或后续优化方向，不作为M1写入前置。fork不产生新身份，raw物理回收后置。详见[M1持久版本](../lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)，现有Package固定分块格式保持其单独权威。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.3 存储与同步底座：lore

- **复用 [lore](https://github.com/EpicGames/lore) 的对象语义与 host 侧能力**（内容寻址 + Merkle 树 + 不可变修订链 + 分块去重 + 稀疏物化 + 轻量分支）。系统内按 D35 实现 no_std 语义子集（blake3 + 自研 FastCDC 分块器），lore 本体经 CLI/server 二进制定位 host 侧；不再声称将 lore crate 直接嵌入系统。
- **统一底座**：软件包仓库与 workspace 数据同步**共用同一套 lore 存储原语**（去重、只读共享、按需物化天然满足"包只读共享不占额外硬盘"）。
- **持久CoW（D133/D137，2026-10-03）**：snapshot/fork共享已授权的不可变对象与未改子树；写入产生新内容和必要元数据，不完整复制软件树、用户数据或guest磁盘。Package、safe、data继续分离owner，物理共享不转移权限或计费归属。具体分块/树结构/保留与回收须独立固定，不能把CoW误解为零碎片或删除即物理退款；M1后置的内存页CoW不限制这里的存储语义。D137明确fork初始默认与父本一致、后续独立写；物理cleaning后置，逻辑删除不虚报已归还空间，满盘明确拒写。
- **persistent raw store 是权威介质**：QEMU 挂载的 raw 磁盘承载 lore 对象、manifest、不可变包版本、依赖对象、workspace 数据和引用账本。FAT `/disk` 仅是经授权的普通/可移除数据面，不承载系统二进制权威。
- **正式 data 格式与服务边界**：normal suffix 使用
  [`raw-store v1`](../../interfaces/storage-formats/raw-store-v1.1.md)；mount/recovery、BootSession、
  StoreDomain、对象流、reference CAS 与 block/MM Buffer 边界见
  [`persistent-raw-store.md`](persistent-raw-store.md)。旧 `DiskBackend` 的512-byte superblock、
  half claim、自动format和内存索引不属于兼容输入。
- **boot protected set 先于普通 store namespace**：同一 raw 介质中的 A/B boot slot 与双页
  boot-control state 由 HiveBase machine generation 的 `BootMachinePolicy` 固定并从普通 block
  namespace 永久排除；磁盘 superblock 只能描述/校验普通 store，不得重新解释、覆盖或扩大
  protected set。exact 事务与 threat boundary 见
  [`boot-slot-v1.1.md`](../../interfaces/storage-formats/boot-slot-v1.1.md) 与
  [`D123`](../../decisions/D123-boot-store-control-authority.md)。
- **shadow 是授权后的上层模式**：只能覆盖明确授权的 subtree，并携带 revision 与 provenance；底层仍由 lore 修订链驱动。
- **同步默认不传播**：temp 永不同步；safe 仅显式 opt-in 且端到端加密；data 按对象 `SyncPolicy`；package bytes 只由 Package Store 管理。远端变更先进入 quarantine branch，绝不直接成为当前 data root、exec 来源或 assembly 输入。
- **同步安全风险（`docs/architecture/foundations/philosophy.md` §2.8 E7）**：修订链只提供可回溯性，不能阻止恶意传播；必须用来源标记、隔离分支、显式授权与 assembly 禁入共同防御。
- **已知张力（演进触发条件）**：lore 是 centralized 服务端架构，与去中心化自组网愿景冲突。当前接受 centralized（POC 单机 local 模式起步），**当"无服务器组网"成为硬需求时**重新评估（届时接口已由引擎抽象隔离，可替换）。
