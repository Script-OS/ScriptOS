## Why

路线图 1.3 要求 Workspace 按声明装配共享包。目前 assembler 从固定地址导入两个平铺演示，真实应用的清单、代码地址和依赖都未进入装配流程。执行 ELF/WASM 已有可复用的 PM 入口。

## What Changes

镜像构建器将包清单和按内容去重的代码写入共享只读缓存。每个交互 Workspace 的 assembler 在冷启动使用本地注册表绑定依赖，VFS 在 /pkg 发布活动应用。PM 通过已有 ELF/WASM 入口运行包并按启动者权限和声明建立能力快照。

## Capabilities

### New Capabilities

- `cordis-packages` 定义预装包的清单、装配和启动。

## Impact

涉及镜像构建、服务注册表、Cordis、VFS 和 PM。运行期安装与卸载、包身份下的数据空间以及可写 CAS 的持久化在后续路线图变更交付。
