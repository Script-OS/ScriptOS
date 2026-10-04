# C5 受权关机与持久关闭

## Why

M1需要显式关机/重启、必要数据持久收尾和真实恢复，shell退出或QEMU退出码不能替代这个闭环。

## What Changes

按已确认[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)停止新业务，完成必要数据和选定业务审计持久化，再关闭存储，由HiveBase最终reset。Clean只证明数据关闭事实，允许最后维护/退出尾部丢失，不要求持久reset witness。D135默认加载器协调服务停止，原owner/PM/D90和HiveBase保有各自职责。

状态为 **PROPOSED / 保证已确认，工程设计中**。最小停止依赖、接口和资源安排继续设计，生产apply未开。

## Impact

POWER-1/2/3、STORE-1、AUDIT-1及单workspace的生命周期消费者。保留有界forced路径和必要恢复，不引入通用跨服务事务层、多workspace并发停止或完整故障自愈。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含3个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
