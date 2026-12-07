## Why

双核验收中，B 已显示初始化后的提示符，A 的切换命令和 Shell 随后又向串口写入了一条成功消息及旧提示符。键盘已交给 B，屏幕显示与实际输入位置不一致。

## What Changes

- Shell 在显示下一条提示符前核对前台归属，首次接受输入前完成本会话初始化。
- 成功切换由目标 Shell 的提示符确认，切换失败仍在原工作区报告原因。

## Capabilities

### Modified Capabilities

- `workspace-shell-init` 增加切换期间的控制台归属约束。

## Impact

改动限于两个交互工作区的 Shell 和 `ws switch` 输出。
