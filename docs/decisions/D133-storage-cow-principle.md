# workspace 持久投影的 CoW 原则（D133）

> 状态：2026-10-03 用户确认存储CoW原则；同日[D137](D137-workspace-persistent-fork.md)明确M1分支称fork、默认父本一致、静止快照及物理回收后置。
> 正文见[存储底座](../architecture/storage/hivebase-layout.md)及[workspace生命周期](../architecture/workspace/lifecycle.md)。

## 决策与理由

workspace snapshot/fork遵循存储CoW：不可变内容按引用共享，修改只产生新内容及必要的
引用/元数据变化，不以完整复制软件树、全部用户数据或整张guest磁盘作为普通fork路径。
软件不可变内容、应用可变safe状态、用户data分别由原owner管理，避免小范围修改牵动整套环境。
分离owner与共享bytes并不冲突：内容相同不授予访问权，fork不复制live handle、凭据或membership。

这与D73/D74的轻量投影、safe CoW分支，以及既有lore内容寻址/Merkle修订方向一致。
M1后置的“CoW”指进程内存页CoW、通用file-backed/shared writable mapping；存储CoW不要求
POSIX进程fork、运行内存快照或第二个normal VM。旧M1“clone投影”命名由D137改为fork，
未来clone的其他语义不在这里定义。

## 后续工程设计

可变文件写粒度、目录/extent索引、小文件组织、FastCDC适用边界，以及跨owner一致版本和
恢复步骤仍需收敛。D137已决定M1物理回收后置：保留有效引用、逻辑删除正确、满盘明确拒绝，
不能把ReleaseObject计作物理空间归还。更完整的owner release/raw cleaner另行交付。

CoW减少未改内容的复制，不保证零碎片或零写放大；通过父本/分支初始一致、双向独立写、
重启恢复与实际空间分配核对形成M1最小闭环，不因缺少完整回收系统否定该范围。
