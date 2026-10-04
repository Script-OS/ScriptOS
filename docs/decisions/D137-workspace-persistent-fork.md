# Workspace 持久分支 fork 与 M1 存储范围（D137）

> 状态：2026-10-03 用户确认当前数据分支操作命名为 `fork`，随后接受静止快照和物理回收后置建议。
> 权威正文见 [workspace 生命周期](../architecture/workspace/lifecycle.md)。

## 决策

M1 的 `fork` 从父本的一个一致持久状态产生独立可写、可持久恢复的分支，默认与父本一致。
默认投影包含父本选定时点的 assembly、data、safe 和 env base；新分支有自己的写入位置，
不可变软件及未修改内容通过 CoW 共享。fork 后父本和分支的写入互不改变对方，用于危险
修改前保留父本。父本后续更新不会自动跟进分支，也不提供自动 merge。

这里的 fork 是 workspace 持久数据分支，不是 POSIX 进程 fork，不复制运行内存或执行现场。
它沿用当前 workspace/User 上下文和有效授权检查，不创建新 UserId、WorkspaceId 或 membership；
身份、凭据、成员关系仍由原控制面管理，不进入快照或被复制。`/tmp`、live handles 和未提交
的 session env overlay 也不进入持久投影。“默认一致”不表示复制这些运行态或安全事实。

`clone` 留给未来其他语义，例如涉及新 workspace 或新用户的操作；本轮不定义其默认行为，
不把创建新用户作为 clone 的必然条件。旧文档将 M1 最小数据投影称为 clone 的地方由 fork
取代，也不保留旧命令别名。未来若创建 workspace，仍必须服从 D119 的真实创建/成员授权事务。

## M1 的简化边界

snapshot/fork 先关闭目标投影的新变更准入，让会修改它的用户应用停止、已有写入收尾，再
固定一致的持久版本。保留执行管理操作所需的基础和存储服务；不做运行中无感快照。
rollback 在旧激活退出后选择持久版本，随后干净启动、重新登录，不恢复旧进程或旧 session。
分支选择/激活的具体接口继续设计，fork 创建本身不承诺立即切换或启动第二个 normal VM。

物理空间回收不作为 M1 验收硬门。逻辑删除必须生效，仍被父本、快照或分支引用的内容必须
保留；逻辑删除或 ReleaseObject 不等于物理空间已归还。没有可用空间时明确拒绝新写入，
Audit 按 D136 暂停新业务。raw cleaner、在线 GC、compaction 和完整历史管理后置，不能为
承诺无限使用而混入本次闭环。容量显示据实际分配事实，不虚报可用空间。

## 对既有决策的影响与验收

D133 的 CoW 原则保持，D111/M1 第 10 项明确为 snapshot/rollback/fork。D73/D74 等旧材料
中“clone 投影”的当前 M1 用法由本决策消歧；新 workspace 的创建授权边界不变，旧 clone
默认创建/owner 的描述不再作为未来 clone 的已定语义。

验收最小覆盖：fork 初始持久内容与父本所选版本相同；双向独立写且共享未修改内容；同盘
重启能找回分支；静止快照和干净 rollback；凭据/成员不回滚；逻辑删除与满盘行为诚实。
具体格式、恢复步骤与资源上界归既有 revision-projection change，不增加服务或公共管理层。
