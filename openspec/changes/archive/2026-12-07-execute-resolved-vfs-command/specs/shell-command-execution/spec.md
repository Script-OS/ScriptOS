## Purpose

约定交互式 Shell 怎样在当前工作区发现前台命令，以及进程管理器怎样启动所选文件，让用户可以给现有工作区加入可执行文件并直接按名称或路径运行。

## ADDED Requirements

### Requirement: 保留 Shell 查找到的文件路径

Shell SHALL 按 PATH 的目录顺序选择第一个普通文件。带斜线的命令 SHALL 直接按绝对路径或相对当前目录的路径解析。PM MUST 启动 Shell 选中的文件。

#### Scenario: 目录顺序决定实际载荷
- **WHEN** 用户在 PATH 中把含有同名应用的目录放到系统目录之前
- **THEN** Shell 启动前一目录的文件，按该应用的约定传递参数

#### Scenario: 显式路径
- **WHEN** 用户输入绝对路径，或在应用目录中输入 `./文件名`
- **THEN** Shell 直接运行相应文件

### Requirement: 启动前台命令并报告结果

PM SHALL 按文件内容启动 ELF 或 WASM，并保留封存系统工具现有的命令行为。命令的启动和退出结果 MUST 对 Shell 可见。

#### Scenario: 独立 ELF 和 WASM
- **WHEN** 用户直接运行未列入系统工具清单的有效 PIE ELF 或 WASM
- **THEN** 对应载荷运行并输出结果，前台执行结束后 Shell 可以接受下一条命令

#### Scenario: 文件存在但不能执行
- **WHEN** 所选普通文件格式无效，或发起方无权读取目标
- **THEN** 启动失败，Shell 报告错误并可继续使用，即使命令名与已安装的平铺工具同名
