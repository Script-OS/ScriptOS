## Context

`put_path_err` 接收了协议错误码，却构造 `FsError::BadPath` 交给另一个格式化函数。串口上的操作名和路径正确，错误名称固定为 `EINVAL(bad path)`。

## Decisions

两个入口共用现有的协议错误名称映射。收到 `FsError` 的入口先调用 `fs_err_code`，按错误码记录的入口直接调用 `fs_err_name`，二者沿用现有的诊断行格式。

## Validation

在 `/disk/packages.sos` 命令的输出区间中逐行匹配对不存在的包执行 `stat` 时的 `ENOENT` 诊断。
