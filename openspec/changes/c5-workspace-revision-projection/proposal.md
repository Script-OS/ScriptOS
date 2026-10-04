# C5 snapshot、rollback 与 fork 持久分支

## Why

data/env/assembly/safe分别可持久，不等于同一时点的workspace快照。M1需要危险修改前保留父本、独立修改分支并在重启后恢复，身份/凭据/membership不随数据回滚或复制。

## What Changes

D133确认CoW原则，[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)进一步确定当前操作命名为fork：初始持久内容及装配默认与父本一致，后续双向独立写、共享未改内容；不创建新UserId或WorkspaceId。clone留给未来其他语义，不设置兼容命令别名。

M1先停止会修改投影的用户应用、收尾写入，再完成一致snapshot/fork；rollback后干净启动并重新登录。复用raw Object/Ref、各owner revision及原assembler协调，不新增通用事务服务。物理回收后置，逻辑删除正确、有效引用保留、满盘明确拒写，不虚报可用空间。

状态为 **PROPOSED / 范围已确认，工程设计中**；具体协议和实现仍由唯一plan开窗。内容组织候选见[CoW设计](cow-storage-design.md)。

## Impact

VFS-4、ENV-1、ASM-1与workspace生命周期，更新M1第10项为snapshot/rollback/fork。未来新workspace/create和clone语义不前移；[raw物理回收](../c5-raw-store-space-reclamation/proposal.md)保持M1后续backlog，不成为本项前置。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含4个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
