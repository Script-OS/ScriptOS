# C5 基础层之后的服务启动蓝图

## Why

M1需要在Foundation完成OSReady之后启动可配置系统服务，并将服务Ready、交互门和每次用户激活分开。D139已选定M1运行组成：有限WorkspaceSeed、每VM单assembler、assembler持有配置选择、普通常驻loader推进服务图，以及Terminal内的typed登录控制。

## What Changes

按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)和[运行组成正文](../../../docs/architecture/lifecycle/m1-runtime-composition.md)，交付格式无关loader接口、默认DAG codec、assembler-owned配置/next-start/last-usable提交、默认常驻loader、SYSTEM与normal服务图/Terminal交互门接线，以及受信host离线恢复工具。详细依赖、源/计划文件、提交/失败路径、验收和消费者见[实施交接计划](implementation-plan.md)。

M1以最小、有界闭环实现D139已定合同：无自动重启循环、自动回退、在线loader替换或guest免认证恢复入口；不新增bootstrap assembler/config daemon/login daemon/第二个Head owner或通用事务服务。历史C4十一根只作迁移输入，不作为Foundation目标。

状态为 **PROPOSED / 架构选择已定，接口与实现尚未完成**。本文与design/implementation-plan不表示协议wire、资源预算、runtime或guest验收已完成；唯一plan/tasks按窗口开窗后才可实施。

## Implementation source

按用户后续澄清，以架构契合和净复杂度为准，[zinit评估](zinit-reuse.md)当前作为设计参考，不设整体移植或最小移植验证门。可独立分离、适配小且有净收益的局部源码仍可选用；其余按原BP1/BP3实现最小loader。未vendor、编译或更改运行代码。

## Impact

依赖D139确定的B1/B3/B4、F1/F2、C3、D2/D3、E2/E3和A2/A3切片。配置owner落在SYSTEM与normal各自assembler；当前SYSTEM assembler是已有实现，normal workspace assembler consumer/path列为计划交付；loader由普通SYSTEM服务实现。Terminal、Audit、Identity/Credential、VFS/Environment仍由原owner change交付。影响接口/格式文档、`crates/shared` codec、assembler owner、普通service loader、host provisioning及对应测试。H-R物理回收不属于本change或M1前置。
