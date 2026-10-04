# 由实际服务持有原实例

## Context

`RamFs::new()` 创建一个 `Rc<RefCell<Inner>>`，inode 克隆同一 Rc；局部实例本来受 Rust 的线程和动态借用检查约束。问题发生在库用 `unsafe impl Sync` 包装进程全局 Option，并用 safe 无参入口在任意调用线程重新取得内部实例。

registry 有8个槽、一个 atomic LEN 和 safe 的全局 reset/register/lookup。LEN 的 atomic 操作不保护 TABLE，也不能使 `&dyn DynFsType` 的对象变成 Sync。lookup 返回对象后，表锁即使释放，非 Sync descriptor 仍可能被其他线程调用。实际生产服务只在 GO 后注册 Lore/Tmp 两个类型，挂载派发使用原 `backend_fs` match，没有消费 registry 查询结果。

## Decision

1. 优先使用已有 `RamFs::new()` 和已有 FileSystem/Inode 接口。在服务的正常初始化点建立一个实例，将其借用贯穿挂载选择、mkdir、tmp write、walk 与时钟更新；请求结束不重建文件树。借用寿命来自实际 owner，不伪造 `'static`，不经另一个公开 safe global 转发。
2. 删除未被实际查询消费的全局注册流程和 safe mutable registry 入口，连同无效初始化支架。纯 `planned_names`、`FsProperties` 或不可变 mount 描述按真实使用保留，不把删除支架扩大为独立的 metadata 重构。如果实施时发现真正的查询消费者，先对账新事实；只有实际需要才能把原表移入真实 owner，不能建立第二表或按线程复制表来维持旧 API。
3. 不用更强 LEN memory ordering、只给 register 加锁、线程局部 host fallback 或单线程注释代替所有权修正。safe API 不能要求调用方履行隐藏的 unsafe 前提。保留单线程实例是合法设计，无需强加 Arc/Mutex 或给非 Sync backend 人工实现 Send/Sync。
4. 复核 service 的 GO 后初始化及每次请求借用；不要因取消库 global，又把同一可变状态移入一个返回任意静态引用的 service helper。`service-vfs` 的嵌套 store/blk/cap 回复等待也可能收到 shutdown；进入退出批准等待后不再接受新的 FS 工作，晚到 FS 命令返回服务不可用，避免为这条异常路径另建隐式全局 RamFs 引用。正常主循环和请求仍由一次构造的原实例提供。原 bin 的 FAT/IPC 私有状态不在本项，正式 SYSTEM VFS 和 per-package activation 也不在本项。
5. 与已有 inode-retention 项协调同一 tmp write 消费者的修改顺序。本项只表达 fs owner/borrow，不顺带改变 inode 身份、`ino()-1` 内部写语义、u64 offset 或 arena 分配政策；这些由原项目各自交付。

## Validation

合法实例 consumer 必须仍能在 safe 代码使用，局部 RamFs 跨线程移动必须继续被编译器拒绝；旧 safe global 和跨线程重新取得非 Sync descriptor 的路径必须消失。检查多个合法实例的状态独立，以及同一服务实例跨请求保留文件内容。回归原 fs tests并构建实际受影响 RV64 服务；核对 shutdown 后的拒绝分支。正常 guest tmp 操作另按可运行启动链验证，不用 host 编译代签 guest。

修复前证据为15项原 host tests、3份仅编译接受和1份预期编译拒绝；都不是修复后通过。验证不执行数据竞争、失效引用或其他 UB，不以实际 guest 并发复现作为修复条件。登录、shell、正式 VFS/Environment 和 `/app`/`/deps` 运行闭包仍按原 C5 验收。
