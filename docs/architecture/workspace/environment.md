# workspace 环境与 env 权威

> 状态：**指针**。权威内容在 [`system-services/workspace-environment.md`](../system-services/workspace-environment.md) §2.22.1（StartupData/EnvBlock/InitialHandleTable 与 D116 env 权威，单一事实来源）。
> env 只是普通配置：权限走 `InitialHandleTable`、身份走内核 sealed execution context、密钥走专用 capability —— 见同节。
