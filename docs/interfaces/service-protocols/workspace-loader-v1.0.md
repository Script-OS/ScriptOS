# Workspace loader 入口合同 v1.0

> BP1 的格式无关语义合同。此文不分配 kernel opcode、handle tag 或 StartupData
> 新字段；BP3 才把它接入真实普通 launch 和状态/停止 consumer。默认 DAG 是可选的
> loader 配置格式，见[service blueprint DAG v3.0](../storage-formats/service-blueprint-dag-v3.0.md)。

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

loader 不获得 PM/MM 的全域 authority、MemoryControl、设备权、认证管理、任意 raw 写权，
也不直接 mint ProcessHandle 或回收资源。SYSTEM 与 normal 各自只向本地 assembler/PM
提交操作；跨 VM 引用须先经 machine-approved 本机通道导出并在接收侧重铸局部引用，
不得传递另一 VM 的裸 handle。WorkspaceSeed 和 Foundation 不进入 loader 子树。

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
