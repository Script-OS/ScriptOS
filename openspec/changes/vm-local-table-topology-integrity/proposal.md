# VmCore 本地页表树拓扑预检

## Why

[页表架构 §2.10.0–§2.10.3](../../../docs/architecture/kernel/address-space-and-memory.md)把普通 root 的本地页表与 incarnation 独占的 external supervisor branch 分开，要求首个 PTE effect 前完成可失败预检，按 exact root/ASID 的 resident-hart closure 释放资源。[D130](../../../docs/decisions/D130-address-space-reclaim.md)同样要求整根 prepare 固定全部 leaf/attachment，任一失败零效果。

当前整根 detach 的 count/hash 与 reverse membership 不拒绝同根重复的本地 non-leaf table。一个 L0 table 被两个 parent slot 指向时，prepare 把同一物理 leaf 计为两条 GVA；commit 清一次 PTE 后才因 retired count 不等 panic，尚未执行 shootdown。另一个缺口是 detach/free_root 只验证目标树内部，没有排除本地 table 被其它 root 引用：隔离 host 观察到 inactive target 的 detach 修改 active peer 的 PTE，以及 free_root 回收 active peer 仍引用的空 table，closure 都只针对 target。

三项补验均直接改写夹具的内核私有页表，记录的是现有机制的完整性预检缺陷；未证明普通用户能构造 alias，未证明完整 production D130 会接受这些伪造的外围 owner 事实。本项不撤销 C4 正常验收或宣布用户可达隔离突破。实测与限制见[逐项审计](../poc-to-target-cutover/reviews/20261003-vm-mapping.md)。

## What Changes

立项在整根 detach/free 的首个 effect 前核对本地 table 拓扑：同根重复/环、跨 root 引用均结构化拒绝；复用现有 VM/lifecycle mutation gate 和有界临时遍历，不增加长期页表 owner 表或另一份 backing authority。commit 的最终重验仍在首个 effect 前，之后保持不可失败尾段。

合法 ResidentPage 的多 GVA leaf alias 与经 seal 采用的 external supervisor branch 保持各自原契约。本项仅修正本地页表 storage 的唯一归属，不能把 data-page 共享误判成 table 共享。

已在原 `VmCore` 有界预检中修复，并将三项观察改为坏输入零效果拒绝测试；权威正文及 C5 apply 状态不变。实施与验证见[拓扑修复证据](evidence/20261005-topology-fix.md)。

独立复审又发现 ASID root binding 不属于 PTE 入边，原预检会误收 peer root 作为 target 子表。原 change 的[待闭合项](followups/20261005-root-binding-preflight.md)现已补齐，修复与复验见[owner 边证据](evidence/20261005-root-binding-fix.md)。

## Capabilities

`skip_specs: true`；既有所有权、effect 与 closure 需求的实现修正，不创建第二份规格。

## Impact

修改限于 `crates/sos-kernel/src/vm.rs` 的整根结构预检及回归测试；复用同一 VM mutation gate，未扩大 profile、lifecycle authority 或 wire。已覆盖 Published D130、空树/未绑定 root 释放、合法 ResidentPage 多映射及 external supervisor branch。真实 RFENCE/SMP、匿名 H4、普通用户启动、Wait 缺陷及 C5 durable Audit 仍由原任务持有。
