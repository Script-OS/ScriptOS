## ADDED Requirements

### Requirement: 声明式共享预装包

系统 SHALL 从包清单读取 name、version、carrier、provides、deps 与 caps。构建器 MUST 拒绝声明载体与代码不一致的包，并以内容地址去重载体。各交互 Workspace 装配时 SHALL 引用同一只读物理缓存中的代码。

#### Scenario: 两个包引用相同内容
- **WHEN** 两份清单引用相同的载体字节
- **THEN** 镜像只保存一份代码，各包保留独立清单、版本和依赖声明

### Requirement: 按实际注册表发布包

每个交互 Workspace 的 assembler SHALL 通过 Cordis 校验并绑定依赖，只发布成功装配的包。VFS SHALL 在只读 /pkg 中列举、读取这些包。

#### Scenario: 逆序和缺失依赖
- **WHEN** 消费者列于其提供者之前，另一个包引用不存在的键
- **THEN** 前两者在依赖就绪后装配，缺依赖的包不可执行且不会遗留提供键

### Requirement: 加载活动包的双轨应用

PM MUST 仅启动已装配的包，并按清单允许能力与启动者实际能力的交集建立应用权限。租约 MUST 沿用现有截止时间。直接执行与 run SHALL 传递实际参数、标准流和退出状态。

#### Scenario: 运行 ELF 和 WASM 包
- **WHEN** 在两个交互 Workspace 中按 /pkg 路径或 PATH 执行已装配应用
- **THEN** 对应载体通过既有执行器启动，应用输出可以捕获，退出码可用于条件分支

#### Scenario: 权限及只读装配
- **WHEN** 应用试图使用未声明的文件权限，或用户试图覆盖 /pkg 中的代码
- **THEN** 受控文件操作被拒绝，安装的载体字节保持原样
