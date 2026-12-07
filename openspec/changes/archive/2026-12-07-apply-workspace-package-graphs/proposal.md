## Why

预装包已经可以从共享缓存运行。当前镜像把候选目录当作启动图，同名包无法保留两个修订，用户也没有入口在运行中安装、切换或卸载应用。一次失败的更新还需要保住原先可用的服务键和可执行文件。

## What Changes

共享目录按名称和版本标识候选，另用声明式图选择每个 Workspace 冷启动时的修订。Shell 提供 pkg list 和 pkg apply。装配器将完整目标图提交给本 Workspace 的服务注册表，成功后发布提供键、依赖绑定和 /pkg 启动视图，失败时保留原图。

## Capabilities

### Modified Capabilities

- `cordis-packages` 增加版本选择、运行期装配和回滚语义。

## Impact

影响包镜像构建、Shell、装配器、真实注册表、VFS 和 PM。继续从已有的共享只读代码仓取载体。
