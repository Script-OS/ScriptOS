# RamFS FileOps 保留完整偏移值

## Why

[VFS逐项审计](../poc-to-target-cutover/reviews/20261003-vfs-environment.md)确认P2：`FileOps::write_at`参数为u64，RamInode却直接`offset as u32`再交给旧write helper。8KiB backend面对`2^32`偏移返回`Ok(1)`并把`original`变成`X`；`2^32+1`改写第1字节，`u64::MAX`变成旧helper的append sentinel。较小但超arena的8193偏移原本会明确拒绝并保留内容。

这是完整偏移被重新解释的机械缺陷。当前旧tmp RPC本身使用u32并直接调用helper，没有本轮观察的u64入口；未证明formal用户可达或正常C4失败。

## What Changes

让RamInode FileOps在检查前保留原u64 offset，以checked范围/长度运算拒绝backend无法表示的请求；拒绝时bytes/len/mtime不变。通用write_at不把最大整数解释成append，append由已有caller显式选取末尾偏移或明确的旧内部操作处理。

本change为 **IMPLEMENTED；限定修正与验证已完成**。offset==0的旧整内容替换语义与正式VFS的显式truncate/write设计分别记录，不借本项重写全部POC I/O。正式durable/partial I/O仍由[C5 E2](../c5-workspace-vfs-environment/implementation-plan.md)交付。实现与验证见[验证记录](evidence/results.md)。

## Capabilities

`skip_specs: true`；既有FileOps位宽与有界I/O，不新增error种类、handle、append协议或第二份规格。

## Impact

已修改`crates/fs/src/fs_impls/ramfs/mod.rs`的FileOps/helper边界并增加定向host回归。保留内部旧u32请求的来源标记，不维护宽整数wrap兼容；不改Native ABI、typed服务、设备、容量常量或M1任务状态。live inode保留由[独立change](../ramfs-live-inode-retention/proposal.md)处理。
