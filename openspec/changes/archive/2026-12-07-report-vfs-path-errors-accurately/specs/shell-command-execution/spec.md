## MODIFIED Requirements

### Requirement: 启动前台命令并报告结果

PM SHALL 按文件内容启动 ELF 或 WASM，并保留封存系统工具现有的命令行为。命令的启动和退出结果 MUST 对 Shell 可见。VFS 记录路径操作失败时，诊断中的错误名称 MUST 对应本次操作回复的协议错误码。

#### Scenario: 独立 ELF 和 WASM
- **WHEN** 用户直接运行未列入系统工具清单的有效 PIE ELF 或 WASM
- **THEN** 对应载荷运行并输出结果，前台执行结束后 Shell 可以接受下一条命令

#### Scenario: 文件存在但不能执行
- **WHEN** 所选普通文件格式无效，或发起方无权读取目标
- **THEN** 启动失败，Shell 报告错误并可继续使用，即使命令名与已安装的平铺工具同名

#### Scenario: 查询不存在的路径
- **WHEN** 命令查询不存在的路径，VFS 的 stat 回复返回 ENOENT 并输出路径诊断
- **THEN** 诊断报告 stat、所查询的路径和 ENOENT
