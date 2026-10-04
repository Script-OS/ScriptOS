# Pinned DMA 的 MM 请求身份受理

## Why

SystemMemory v1 要求 request id 在当前 exact Process generation 内严格单调，同一完整 key 只恢复原请求。device、bulk 和匿名路径保存原 MM layout 的 request high-water；Pinned DMA adapter 使用不可变 registry，仅解析 caller/AddressSpace，然后把 request/profile 直接交给 kernel op5。它没有把这项请求接入原 MM 受理事实。

主机观察在 device request=2 已提交后，用规范化 DMA request=1、2、3 分别通过原 authorization、decoder 和 target resolution，高水位始终为2。kernel 的既有三根夹具也接受先前 device 请求使用过的 request=1。两者是独立路径证据；本轮没有执行完整 MM binary/Endpoint→op5，也没有证明重复 pin、grant 续期或普通用户可达。正式 block/rng 当前使用 Reserve=1、DMA=2，因此该缺口不等于当前启动必然失败。

## What Changes

在原 MM requester/root/profile 事实内受理 Pinned DMA：新请求遵循共用高水位，绑定 operation/profile；已受理请求只恢复原字段及 kernel 首次 publication。较低且未受理、其它操作已占用的 key、字段漂移均须在 op5 effect 前结构化拒绝。ambiguous outcome 保留原请求和消费事实。

状态 **已实施**。本项修正的宿主、正式 MM 构建和栈证据见[evidence](evidence/20261005-mm-pinned-dma-request-identity.md)；原错误现状和失败观察仍保留在[逐项审计](../poc-to-target-cutover/reviews/20261003-mm-request-identity.md)。

## Capabilities

`skip_specs: true`：落实已有 Process/request 契约，不新增 wire、兼容入口、全局 request authority 或可配置实例数。

## Impact

拟限于 MM Pinned DMA 受理、service adapter 与相关回归。沿原 root 的有界状态保存请求，不把已有 boot-resident pin伪装为新 virtual reservation，也不重复收费或复制 kernel pin journal。kernel op5 的 profile/backing/source grant权威保持原事务所有权。

本项与 bulk profile 单次发布、匿名 journal、普通 D90 completion/reuse、动态DMA和C5用户启动分别处理。
