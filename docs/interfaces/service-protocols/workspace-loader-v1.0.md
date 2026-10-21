# Workspace loader 入口合同 v1.0

> BP1 的格式无关语义合同。此文不分配 kernel opcode、handle tag 或 StartupData
> 新字段；BP3 才把它接入真实普通 launch 和状态/停止 consumer。默认 DAG 是可选的
> loader 配置格式，见[service blueprint DAG v4.0](../storage-formats/service-blueprint-dag-v4.0.md)。

## 入口与授权

各 workspace 的唯一 assembler 选定 exact loader PackageRevision/Action，经普通
StartPrepare/StartCommit 启动该 loader。Start 上下文绑定本地 workspace identity、
workspace generation、loader instance epoch、所选配置 revision 与受限只读配置 view 的
长度和摘要。只读 view 只能读取本次选定配置的 exact 字节；它不提供 raw-store 枚举或写入。
assembler 同时交付限于本 workspace 与本次 loader instance 的服务 launch、状态观察、
停止能力及 clock。配置字节、其中声明的服务或自报 workspace ID 都不能铸造这些能力。

本代只读view由loader的Namespace在`/system/loader/configuration`提供，覆盖已提交配置
record的payload slice，按view相对offset每次读取
1–480字节直至EOF。assembler把已提交Selection的配置ObjectId固定到Kernel返回的本次
loader selector；只有匹配的revision/instance/selector能读取该路径。配置总长不超过
256 KiB。assembler在发布view前独立核对完整record、所选target与持久来源；loader只
读取payload，须核对完整payload与启动上下文所绑定的长度、摘要和配置revision，之后
才能报告最小交接或启动图节点。

本次所选 loader 的普通 StartupData 在原调用者参数末尾追加一个 `lc2:` 参数：按顺序
将 32-byte configuration ObjectId、little-endian u64 configuration revision、
little-endian u32 payload 长度、32-byte payload 摘要、little-endian u64 workspace ID、
little-endian u32 workspace generation、little-endian u64 loader launch operation，及
11 个 little-endian u64 的原机器 `ResourceLimits`（按既有字段顺序）拼接，再逐字节编码
为小写十六进制。零 workspace/generation/operation、无效预算和旧前缀均拒绝。
摘要使用 `ScriptOS Package Object v1\0` 域的 `object_hash(payload)`；ObjectId 是
已提交的完整 configuration record 的 RawStore ObjectId。loader 从最后一个 argv
解析此绑定，按受限 Namespace view 读取恰好声明的 payload 字节并确认 EOF、长度和摘要，
然后才解析和准入配置。当前 SYSTEM 首次选择由原 assembler 在提交 Selection 前对
同一 payload、机器 workspace 与 parent limits 做整图核对；它在构造原 ordinary Start
时追加此参数，同时将同一 launch operation 用作 Namespace selector。参数本身不授权
RawStore 读取或节点启动；Workspace/instance 的访问范围仍由 Kernel Namespace binding
与 assembler 的 selector/revision/instance 核对限定。后续普通 launch 仍由 assembler
独立复核 actual grant、资源与原 source，不从参数生成权限。

loader 不获得 PM/MM 的全域 authority、MemoryControl、设备权、认证管理、任意 raw 写权，
也不直接 mint ProcessHandle 或回收资源。SYSTEM 与 normal 各自只向本地 assembler/PM
提交操作；跨 VM 引用须先经 machine-approved 本机通道导出并在接收侧重铸局部引用，
不得传递另一 VM 的裸 handle。WorkspaceSeed 和 Foundation 不进入 loader 子树。

### BP3 单节点启动调用线级约束

本代在同一 Namespace 句柄上分配 `LAUNCH_NODE` Start 操作 6，独立的
`RIGHT_LAUNCH_NODE=4`；只有本次所选 loader 的原初 grant 可同时持有 Read、
ReportHandoff、LaunchNode 和 StopNode 位（`RIGHT_STOP_NODE=8`）。请求恰有一个非零 `u32` DAG 节点 ID（inline word 0；
word 1 为零）、零 descriptor words 与一个零权 Namespace Borrow，deadline 为 grant 的
有限绝对时限。调用者不提交 target、workspace、Assembly 名、ProcessHandle 或预算。
Kernel 认证本地 System caller、句柄与 Borrow 的精确绑定；assembler 再按该绑定查
已提交且保留的图，只在最小交接后解析该节点，并经原 LA→MM→PM 操作启动。

成功回复的两个非零 inline word 分别为原 assembler launch operation 与原 PM
Started lifecycle epoch，且没有结果 handle；其他 Namespace status 必须返回两个零
word、零结果 handle。Started 不是 Ready。loader 在发起 Start 前把该节点置于待决，
结果未知时保留原 Invocation 与图状态，不为同一节点新建 Start；assembler 同样保留
原操作和 custody，直到原 owner 的结果明确。状态观察、完整 cleanup receipt 与 clock 的
后续 BP3 wire 仍需接到各原 owner 后，此调用才能作为完整 loader 控制能力验收。

`STOP_NODE` 是同一受限 Namespace 上的 Start 操作 7，请求 inline 为非零
`[node_id:u32,child_lifecycle_epoch:u64]`，固定一个零权 Namespace Borrow，零 descriptor
words。Kernel 认证原 view，assembler 再核对本次选中 loader、原节点与 PM Started epoch，
只向本地 PM 提交 `[launcher_epoch,child_epoch]`；loader 不获得 Process coordinator。
成功回复 `[D90_exit,child_epoch]` 且无结果 handle；失败 status 的 inline 全零。
该成功只证明 D90 已发布，仍须消费原 owner 的 completion/cleanup 收据才能把节点记为 Stopped。

## 生命周期

loader 对 exact instance 先报告最小交接：已收到并核对启动上下文、只读配置 view 与
scoped 能力。它不表示图节点 Live、Ready 或业务目标可用。随后可报告 `Loading`、
`TargetsReady`、`Failed`、`Stopping`、`Stopped`；状态观察须带同一 workspace/
generation/instance epoch 与单调序列，旧代、错实例或倒退状态不能被当成当前结果。
`TargetsReady` 仅表示本次配置声明的全部必需目标已有各原 provider 的 exact Ready
事实；last-usable 持久提交仍由 assembler 单独完成，状态报告本身不是持久收据。

默认 loader 验证整份配置和来源后才发起任何节点 launch。服务 Start 与 Ready、失败、
退出仍由原 owner 给出；loader 只编排依赖和观察，不代签。由它启动的普通服务由
assembler 密封 `BoundToLauncher=loader`；loader 死亡时，本地 PM 依已有死亡与停止合同
处理该子树，不依赖已死 loader 执行清理。跨 VM 容器由 HiveBase 持有。

Stop 请求与结果绑定 exact instance、请求序列和已选配置：停止新的依赖 launch，
请求原 owner 停止受影响服务，消费终结/清理收据后报告 `Stopped` 或明确失败。
未知效果按原 operation ID 查询，不换 ID 自动重发；没有自动重启、自动选 last-usable
或在线替换 loader。坏图保留诊断并等待显式恢复。具体调用 wire 与持久选择由 BP2/BP3
在其原 owner 接线时固定，本接口没有第二个状态 owner。
