## Why

跨 Workspace 邮箱已支持最多 32 字节的帧。现有 `ws` 命令要多次进入内核才能完成一帧；同工作区的两个进程若在中途被抢占，可能交错使用同一个分片暂存区。SDK 需要一次调用收发一个完整帧。

## What Changes

- 为原生、WASM 与已有 `ws` 命令共用整帧收发，保留来源、实际长度、原始字节及邮箱错误码。
- 将同一帧的 HS 分片操作放入一次 VS 系统调用，复用已有邮箱和指标。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk` 增加受控的 Workspace 邮箱收发。

## Impact

涉及用户态 Workspace 调用约定、VS 转发、SDK、WASM 执行器和 `ws` 命令。沿用现有硬件分层、Workspace 操作码和 HS 邮箱。
