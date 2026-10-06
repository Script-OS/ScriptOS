# Service blueprint DAG v1.0

> **Historical, inactive format.** New configurations use [Service blueprint DAG v2.0](service-blueprint-dag-v2.0.md).
> The v1 bytes below are retained to document the retired layout; they are not accepted by the
> current codec.

> BP1 默认 loader 的无权威配置字节。其它 loader 可使用不同格式，但必须遵守
> [workspace loader 入口合同](../service-protocols/workspace-loader-v1.0.md)。解析成功
> 只证明 canonical 图形状，不证明 PackageRevision、provider、权限、资源预留或 Ready。

## 边界与上限

所有整数为 little-endian，长度以字节计；保留字节必须为零，没有尾随数据。节点按非零
`node_id` 严格递增；边按 `(dependent, prerequisite)` 严格递增，同一对不能同时给
`Requires` 与 `StartAfter`。至少一个节点及一个必需目标。最多 64 个节点；同一无环图
最多 `64×63/2=2016` 条边。固定记录使最大字节数为 `32+64×136+2016×12=32928`，
小于 raw-store 单 Object 的 256 KiB payload 上限。这个结构上限不是 VM 的实际内存、
句柄或 CPU 授权预算，生产预算须由本次机器和服务工件单独核准。

| 区域 | offset | 字节 | 内容 |
|---|---:|---:|---|
| header | 0 | 8 | ASCII `SOSDAG01` |
| | 8 | 2 | version `1` |
| | 10 | 2 | header bytes `32` |
| | 12 | 4 | exact total bytes |
| | 16 | 2 | node count `1..=64` |
| | 18 | 2 | edge count `0..=2016` |
| | 20 | 1 | workspace kind：`1` SYSTEM、`2` normal |
| | 21 | 11 | 零 |
| nodes | 32 | `node_count×136` | 依 node ID 严格递增的固定记录 |
| edges | 紧随 nodes | `edge_count×12` | 依上述二元组严格递增的固定记录 |

每个 136-byte node 记录：offset 0 `node_id:u32`，4 `action_entry:u32`，8
`package_revision_digest:32`，40 `required_target:u8`（0/1），41..47 零，48..135
为现有 `ResourceLimits` 的 11 个 `u64`，按 `period_ns`、`cpu_time_ns`、`io_bytes`、
`virtual_pages`、`preserve_pages`、`resident_pages`、`io_queue_entries`、`processes`、
`threads`、`handle_entries`、`inbound_invocations` 顺序。revision 不得为零；
`ResourceLimits::is_well_formed` 与其页额度的 `MemoryPageLimits::is_well_formed` 均须成立。
`action_entry` 是 exact package manifest 的
Entry ordinal，必须由受信 Package consumer 对该 revision 实际读取并核对；配置不能
自报一个名字来替代 exact Action。node ID 只在此图中定位，不是进程、handle 或身份。

当前 node 仍缺少可持久重建的 exact Action 目标引用：同一 PackageRevision/Entry 可随
provider/deployment 选择绑定到不同 Assembly、Action 和 LoadPlan。此 v1 codec 只可作
host 结构验证；BP1/F1 的[开放任务](../../../openspec/changes/c5-service-startup-blueprint/tasks.md)
须先覆盖普通 SYSTEM 与 User 目标并修订格式，BP3 才能把图节点交给真实 launch。不能
将 Entry ordinal、host 组合输入序号或配置自报 digest 视为 ActionHandle 或启动授权。

每个 12-byte edge 记录：offset 0 `dependent:u32`，4 `prerequisite:u32`，8
`kind:u8`，9..11 零。两端必须是本图不同节点，所有边合并后须无环。`kind=1 Requires`
表示先等 prerequisite 的 exact Ready，并把失败传播给 dependent；`kind=2 StartAfter`
只要求先发起 prerequisite，不等待其 Ready，也不继承其失败。两种边均参与启动次序
的环检查，不能互相替代。`required_target=1` 标记本次图完成和 last-usable 的目标；
它仍须等待该节点及全部 `Requires` 前置的原 owner Ready。

本格式只描述一个本地 workspace 的普通服务图，不表达跨 VM 裸 handle、任意远端
launch 或 Foundation/WorkspaceSeed。跨 VM 服务事实先按 B3 导出为当前侧受权局部
引用，实际 provider 与授权在启动前由 assembler/loader 检查。

## 准入与拒绝

`shared::service_blueprint` 借用字节解码，按固定顺序检查 magic/version、长度/容量、
保留位、节点/边顺序与引用、无环。`encode_into` 使用调用方缓冲区并回读同一 parser，
不引入第二套接受规则。启动前 assembler/loader 还必须比较受信选择的 workspace、
exact PackageRevision/Action、provider、scoped grant 与 exclusive resource；再按本次
批准的 `ResourceLimits` 逐节点核对声明 ceiling，period 必须一致且每项不超过父额度；
预算自身的页数转字节也须可表示。子 ceiling 可以重叠，这一步不预留其总和；整图已知
最低实际需求、真实reservation与父级当前占用仍由assembler/MM/PM原owner在副作用前
核对。`check_admission` 接受调用方独立批准的预算和只读节点检查回调；
回调不能从图自报字段制造权限，检查通过也不是实际资源预留。

非法长度、未知 revision、重复或缺失节点、错序、环、非法资源形状确定拒绝整图。
错 workspace、wrong PackageRevision、缺 provider、越权、exclusive 冲突或超预算均须
在首个 launch 副作用前拒绝；已取得的旧状态或普通配置字节不能使拒绝图运行。
BP1 不定义持久 next-start/last-usable record、真实调用 opcode、owner Ready 回执或
guest 启动结果，这些分别归 BP2/BP3。
