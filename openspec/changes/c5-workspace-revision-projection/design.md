# C5 snapshot、rollback 与 fork 持久分支 — 设计

## Status

D133/D137已确认CoW、fork语义、静止快照和物理回收后置。D139固定目录owner、CoW组织及串行选择journal，格式/接口字节布局为H1产出，生产实现未开；不重复询问已定范围。

## Context

权威：[workspace](../../../docs/architecture/workspace/lifecycle.md)、[data/safe](../../../docs/architecture/workspace/app-deps-safe-data.md)、[env](../../../docs/architecture/system-services/workspace-environment.md)、[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)。前置E/F持久owner和G普通命令入口，数据组织选择见[CoW设计](cow-storage-design.md)。

## Decisions

1. fork产生当前workspace上下文内独立可写、可恢复的数据分支，默认固定父本同一一致时点的assembly/data/safe/env base。不可变内容共享，双方后续写互不影响，父本更新不自动跟进。clone未来另定，不由fork创建用户、workspace或启动第二VM。
2. 不复制tmp、进程内存、live handles、session env overlay、UserRecord/CredentialRecord或membership。当前授权仍检查，parent不产生新权限，也不恢复旧session。
3. M1先关闭目标投影的新变更准入，停止会修改它的用户应用并收尾已有写入，再固定一致版本；管理路径与基础存储服务继续工作。不实现运行中无感快照，不设计任意进程内存checkpoint。
4. 各owner给出同一静止边界的持久revision，保留完整引用，再发布不可变snapshot/分支选择结果。不能逐服务读latest拼成不存在的时点。D139固定复用raw对象、Head与原operation结果，一次处理一笔管理操作，避免新增协调服务。
5. fork分配独立写Head，共享已授权不可变对象。发布成功后重启应找回同一分支；未知结果遵守原raw恢复规则，不能换ID重做未知写。分支选择/激活与fork创建为不同操作，创建不暗含自动切换。
6. rollback先结束旧激活和writer，选择同一snapshot的全部参与revision，再干净启动、重新认证/admission。原assembler记录必要的恢复选择，各owner按已有持久结果完成；恢复未结束时不开放混合版本。D139固定assembler先持久目标tuple/commit决定，各owner幂等切换，全部一致才解屏障；决定前失败不改选择，决定后只能继续完成或停诊断。
7. raw不递归解释业务树，完整引用由原owner保存。M1不要求物理cleaner；删除名字或释放claim不能报告物理空间已归还。保留父本/分支/快照仍可达内容，满盘结构化拒写。完整owner回收、compaction及raw reclaim后置。

## Interface Gate

固定snapshot/fork/restore权限、静止管理操作入口、canonical revision tuple、分支结果及选择接口、持久发布与恢复步骤、原owner的引用保留。M1不提供clone别名，不预造新workspace创建协议或任意子集选择API；默认父本一致即可形成闭环。E1固定D139选定树/extent的唯一字节格式，H1只引用其revision而不另造格式。

## Validation

父本A→静止快照/fork→分支B写入而父本仍A；父本再写不影响B；同盘重启可找回两者及其共享内容；rollback到选定版本后干净登录；凭据/成员不回滚，tmp/旧handles不复活。覆盖关键发布/回复丢失/恢复中断、逻辑删除、空间不足的拒绝；不要求在线快照、多VM同时执行或删除后立即物理退款。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出H1, H2, H3, H4的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
