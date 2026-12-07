## MODIFIED Requirements

### Requirement: 加载活动包的双轨应用

PM MUST 仅启动已装配的包，按清单允许能力与启动者实际能力的交集建立一般应用权限，并保留其截止时间。对包私有敏感区的权限 MUST 由清单声明和用户对该包的显式限时授权共同决定。直接执行与 run SHALL 传递实际参数、标准流和退出状态。

#### Scenario: 运行 ELF 和 WASM 包
- **WHEN** 在两个交互 Workspace 中按 /pkg 路径或 PATH 执行已装配应用
- **THEN** 对应载体通过既有执行器启动，应用输出可以捕获，退出码可用于条件分支

#### Scenario: 权限及只读装配
- **WHEN** 应用试图使用未声明的文件权限，或用户试图覆盖 /pkg 中的代码
- **THEN** 受控文件操作被拒绝，安装的载体字节保持原样

## ADDED Requirements

### Requirement: 工作区内的包私有文件空间

VFS SHALL 依据 PM 绑定的包身份执行路径访问控制。同一 Workspace 的应用 MUST 按已有文件权限共享 /data，只能访问自身名称对应的 /safe/<包> 和 /tmp/<包> 私有内容。包身份随执行实例固定，同名修订共享敏感数据。不同 Workspace MUST 保留独立的数据与授权状态。

#### Scenario: 两个应用访问共享数据和私有内容
- **WHEN** 两个有读写能力的包在同一 Workspace 启动
- **THEN** 它们能交换 /data 中的文件，各自只能读写和列出本包的私有内容

#### Scenario: 最后实例退出
- **WHEN** 包的最后一个实例正常返回或故障退出
- **THEN** VFS 回收该包临时目录中的内容，下一次启动得到空的临时空间，敏感文件仍在

### Requirement: 用户按包授权敏感目录

系统 SHALL 允许用户给指定包名授予或撤销时限 CAP_SAFE_ACCESS。VFS MUST 对每次私有敏感区访问检查授权，普通 Shell 的敏感区租约不得代替包授权。

#### Scenario: 授权与撤销
- **WHEN** 用户为声明了 safe_access 的包授予有效租约
- **THEN** 该包可以按其文件权限访问自身敏感目录，另一包仍不能访问，撤销或到期后下一次访问即被拒绝

#### Scenario: 另一工作区启动同一包
- **WHEN** A 写入私有文件，B 独立授权并启动同名包
- **THEN** B 看不到 A 的私有文件或其租约，切回 A 可以访问原文件直至租约到期
