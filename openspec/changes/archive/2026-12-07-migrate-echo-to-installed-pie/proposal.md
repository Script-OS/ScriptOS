## Why

Shell 脚本频繁执行 `echo`。同一工具现在既作为固定基址镜像装进只读系统目录，又单独占用启动缓存和装配器中的版本记录。两条入口已有共同的分页 ELF 装载器，可以使用同一份安装文件。

## What Changes

- 将 `/bin/echo` 安装为使用现有 SDK 的分页 PIE，保留命令的参数与输出格式。
- 让 `run echo` 通过现有路径转发执行封存的 `/bin/echo`，移除专属的平铺启动缓存和装配分支。

## Capabilities

### Modified Capabilities

- `shell-command-execution` 增加 echo 两种入口及其捕获约定。

## Impact

涉及 echo、run 的参数转发、启动镜像、PM 和装配器。其余演示包继续使用现有装配协议。
