# 普通旧 guest 创建前初始化完整 backing

## Why

旧 `lifecycle::create` 分配可复用region后，`init_guest_slot`只复制`image_len`个字节，再发布Ready上下文。`destroy`/`region_free`不清内容，下一次create会把完整region映射给新guest，因此旧镜像尾部和镜像之外的旧内容可留在新guest所属范围内。固定identity fixture也使用同一初始化入口。

本项限定旧identity镜像创建路径的内容初始化，不声称实际guest已读取旧数据；正式C4的resident/scrub authority有独立合同，不能据此推断正式回收同样缺失。审计及原代码宿主观察见 [生命周期报告](../poc-to-target-cutover/reviews/20261004-legacy-guest-lifecycle.md)。

## What Changes

在原guest初始化owner中，按已获得的有效region完整初始化内容，再复制原镜像并发布Ready。保持region/页表/槽位的原失败回滚、配额和复用方式。正常镜像内容不变，未被镜像覆盖的区域以明确的初始值交给新guest。

本 change 已在原 identity 初始化 owner 内实现完整 backing 初始化；宿主、RV64 与未执行边界见[evidence](evidence.md)。

## Capabilities

`skip_specs: true`。补齐既有guest隔离/内容初始化不变量，不增加ABI、服务、第二份backing表或正式scrub receipt。

## Impact

改动限于 `crates/hivebase/src/lifecycle.rs::init_guest_slot` 及其定向回归。QEMU loader拥有内容的kernel/B fixture和局部offset probe走其他入口，其已装载镜像不被擦除；restart仍是同一guest的原操作，不扩张成全workspace重建。workspace grow/shrink、散帧前缀、正式C4/D130与M1 runtime分别沿原项目。
