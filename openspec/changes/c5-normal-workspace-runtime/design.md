# C5 normal workspace 的真实执行容器与跨域服务 — 设计

## Status

M1 target设计；B1已有 shared 画像、source/slot/control codec 和九 raw caller 值层的局部合同，生产签名源、启动consumer和运行验收尚未完成，见[画像证据](evidence/20261005-b1-shared-profile.md)、[source 证据](evidence/20261005-b1-source-codec.md)、[slot/control 证据](evidence/20261005-b1-slot-control-codec.md)与[raw domain 证据](evidence/20261005-b1-raw-domain-policy.md)。

## Context
权威：[启动](../../../docs/architecture/lifecycle/boot-and-initialization.md)、[权威分工](../../../docs/architecture/foundations/authority-and-trust.md)、[内存](../../../docs/architecture/system-services/memory-service.md)、[跨域IPC](../../../docs/architecture/kernel/ipc.md#21611-跨-workspace跨机器与重放防护)、[realm选择](../poc-to-target-cutover/native-realm-design.md)。
[D132](../../../docs/decisions/D132-local-sos-authority.md)已确认本机每SoS实例PM/MM/Audit作用域。D139已固定单assembler、分阶段seed与本机typed通道，见[裁决记录](../poc-to-target-cutover/m1-architecture-decisions.md)。当前不设计跨机器workspace。
基础Ready之后的服务分类与可替换流程另由[D3蓝图change](../c5-service-startup-blueprint/design.md)联合设计；D134确认下一次启动生效，D135确认基础资源Ready即OS启动完成。本项与D3逐项证明每VM基础闭包及OSReady后的服务交接，不能继承C4全部roots；normal可信bootstrap、预算及跨kernel授权仍由本项闭合。 D135已定就绪蓝图末项启动可替换加载器、最小交接即完成；本项需交付所选加载器的可信启动上下文/配置读取入口/能力，不等待上层图验证或登录Ready。配置入口已确认受限/只读/绑定本次版本且先于完整用户VFS就绪；默认加载器独立常驻。配置由本地assembler自域raw恢复并提供exact RO Buffer view，issuer为该assembler的scoped普通launch权。

## Goals / Non-Goals
默认唯一normal VM的独立执行与同机跨域服务。外来guest、可选kernel、多normal并行/focus、轻量sandbox和网络transport后置。

## Decisions
1. kernel/VMID/G-stage由HiveBase；Process/VS页表由对应kernel；每个Mapping只有一个MM owner；每个AssemblyHead只有一个assembler writer。本地PM/MM/Audit已定；每VM一个assembler从自举到运行持本地Head/launch权，SYSTEM只交只读初始输入、不发生运行Head交接；上层服务图策略由D135常驻加载器承担，登录节点内部保留typed流程，不再把bootstrap assembler持全部激活编排权当默认前提。交接须明确一次发布，不能两边CAS同一Head。
2. 默认workspace在admission前可以是机器策略固定的无用户容器；catalog持其真实generation。初始membership只由Identity首用户事务生成，容器存在不等于用户进入授权。
3. kernel来源复用machine批准的exact revision和load-ready格式，normal roots来自已验证sealed输入。source lease、Wired准备、PM-first、MM接管、source revoke和失败cleanup复用现有事务并参数化owner作用域，禁止复制host fake runtime或恢复QEMU loader。
4. gateway以异步有界channel连接两个kernel。两侧局部表分别分配ObjectRef/epoch，关联exact machine/workspace/kernel/channel generation和单调request sequence；trusted origin/current provider/charge由本地kernel认证后封装，目标不信普通payload身份。
5. provider仍由Assembly/机器policy选择。gateway不能全局搜索InterfaceId、放大rights/deadline/budget，或把RawHandle/VA/PID/ReplyHandle原值作为目标侧权限。
6. 跨域cap在目标侧重验并铸造局部引用。Move先escrow、目标接收后唯一提交，未知结果时source不得恢复使用；Borrow受同一调用寿命约束；Buffer在M1采用bounded copy且保留typed custody，禁止共享可写整guest内存。不支持类型明确拒绝，不做generic bytes转发。
7. Cancel/deadline、reply-loss、peer death、channel epoch变化保持原operation。transport未知不自动重发非幂等业务；业务journal仍由原provider持有。
8. fault/pager与D90不能依赖可分页gateway控制页或死亡peer。启动前证明Wired闭包、emergency reserve、无循环调用；Foundation death沿本地根失败策略收束，seed/普通服务按D139依赖范围停止，不原地换MM。
9. 每个kernel的Audit准入先于Invocation；D132已固定collector为本kernel作用域，必须与A固定seal/ack、domain和容量，不让gateway代签durable。

## Interface and Resource Gate
输出每VM exact roots/entry/StartAfter/Ready/stop依赖、gateway创建权限、schema/tag/rights、transfer白名单、queue/byte预算、replay window、drain。逐项证明各MM/PM/Audit owner集合不重叠及全机额度求和。
现有16-root容量不是全机拓扑限制；先推导真实roster再版本化有界表示。RAM minimum含两个kernel、Wired根、栈/页表、gateway与维护预留。

## Risks
单guest换身份、双assembler writer、远端fault依赖自身补页、Audit/gateway互等均会制造假闭环。所有sequence防回绕；unknown不可退款。

## Validation
host：串域/错代、Move replay/取消、资源原子性。cross/ELF：Wired与栈。QEMU：真实独立G-stage/VMID、User不可见SYSTEM映射、SYSTEM服务调用来源/计费、peer死亡/重启stale拒绝、全部enabled hart实际normal负载、最终D90回收。旧资源机制证据不代签本项。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出B1, B2, B3, B4的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
