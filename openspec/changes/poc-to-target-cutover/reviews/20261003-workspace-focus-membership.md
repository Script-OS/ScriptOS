# Workspace 创建、focus 与 membership 逐项审计（2026-10-03）

基线 HEAD：`c2483709be45f70213f796f839f49a2beb12930d`。对 FOCUS-1、IDENTITY-2、D119/D120、D137 和当前 W1/W2 动态生命周期逐项核对 24 条。确认两个限定 P2 实现问题：[动态槽选择](../../legacy-workspace-dynamic-slot-selection/proposal.md)、[散帧/连续前缀完整性](../../legacy-workspace-scatter-prefix-integrity/proposal.md)，另立[restart 说明对账](../../legacy-workspace-restart-contract-reconciliation/proposal.md)。三项均 PROPOSED，15 项实施任务未勾选，本轮没有修改 OS 实现。

## Scope and evidence

FOCUS-1/IDENTITY-2 明确 M1 后置。M1 是单 normal workspace 的 provider-local trusted-presentation/session attach，D137 fork 是当前上下文内的持久数据分支；不为 M1 新增多 VM focus/group 硬门。工作树 D137/D139 等并行设计作为冻结输入，不纳入本轮实现、改写或批准 apply。

完整核对 workspace.rs 的分发/表/前台/动态生命周期和 alloc.rs 区域分配路径；阅读 lifecycle/context、kernel syscall、HS trap/RPC、rotation/secondary parking、ws app/shell 的相关边界。核对 membership/DataGrant codec、创建日志的初始 membership 校验和 namespace recipient 检查。未重复先前 MM gateway/all-hart、D90 和 Identity recovery 全量审计，也不以局部 Atlas 空结果证明全仓不存在任何其它实现。

新执行 16 项既有 shared host tests 均通过；8 条隔离观察执行嵌入的**原 workspace.rs 与 alloc.rs 全文**，外部 lifecycle、frame accounting、MMU/hfence、console 为模型。它们没有执行 guest binary、真实页表写入或 TLB。首轮链接因观察器漏带 PAGE_TABLE_POOL_START 依赖失败，修正 harness 后链接及八个子进程均 RC0；失败原件保留，不计观察数。原 argv/UTC/RC/SHA、原始输出、输入快照与只读 verifier 见[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/workspace-focus-membership-20261003/README.md)。

## Clause review

| ID | task/spec 条款 | 当前实现与判定 |
|---|---|---|
| W01 | M1 与多 workspace/group 范围 | plan FOCUS-1/IDENTITY-2 和 tasks backlog 均后置；sessions §2.22.4 明确 M1 不运行 FocusOperation。当前单 seat attach 不能代签多 workspace，后置缺口也不新增 M1 阻塞门。 |
| W02 | 权威由 typed caller/permit 提供 | 旧 ws app→syscall12→VS ecall→HS RPC→ws_dispatch 仅传 op/id/units，沒有 User/session/membership 参数。它是 legacy guest-slot 控制，不能当正式授权接口。 |
| W03 | 创建先有 invisible Draft | 当前 ws_create 创建探针并直接 register 进入 rotation，没有 D119 invisible Draft 与 exact permit/OperationId。这属于既有 IDENTITY-2/FINAL 迁移，不另造 supervisor 或默认用户。 |
| W04 | WorkspaceCreatedFact 唯一 commit | 初始 Identity 创建日志校验 Prepared/direct User/epoch1/source/token，不等于跨 workspace Membership/Assembly prepared receipts 和 HS commit。codec 成功不授予 admission；reply-loss/recovery 矩阵继续原任务。 |
| W05 | 每个 target generation fresh admission | 目标允许复用窄认证 freshness，仍须对 B generation fresh admission；source membership/resource/session/context 不转移。现有 ws_switch 检查整数目标，没有该正式认证闭环，不把 `self` 查询当认证。 |
| W06 | Group 是 schema shape | MembershipRecord/DataGrantChoice 可编码 Group，membership 四状态均结构有效，8+8 tests 证明 framing/rights/非零值/zero-write，不能证明 group 身份、有效成员或授权。 |
| W07 | 当前 direct recipient 校验 | namespace_bindings check_recipient:370 要求 input.user.map(User)==subject，Group 在该检查被拒；identity_creation:226 要求 initial subject 为创建 User。静态检查不是运行 admission，亦未发现此两处把 Group 当 User 接受。 |
| W08 | Group epoch/default owner 分阶段 | 稳定 GroupId、扁平 User→Group、derived grants/revocation 与有效 DefaultCreateGroup 归 IDENTITY-2；无 group password/nesting/core uid/gid。目标不能由两个 tagged codec 分支代签，不新增占位 group API。 |
| W09 | 持久 fork 不复制身份 | 当前 D137 沿用同 workspace/User，不创建 UserId/WorkspaceId/membership；数据分支排除凭据、成员、tmp/live handles/session overlay。snapshot/fork/rollback 接线由既有 C5 revision-projection，不把旧 B-clone cache 当该持久分支。 |
| W10 | focus 以同一逻辑事实提交 | 旧 set_foreground:241/426 写裸 id，未结合 scheduler/SeatBinding 的 FocusEpoch。新 FocusRecord/one-shot permit 已由 FOCUS-1 定义，不能把输入目标替换称原子 focus。 |
| W11 | 拒绝切换保持原前台 | 原 ws_switch 检查在册、live、interactive；隔离 switch-probe 返回 InvalidArg，foreground 仍 0。只有这一拒绝路径观察，不宣称 TerminalSession/seat 成功切换已测。 |
| W12 | 输入与四类 epoch 独立 | 旧裸 FOREGROUND/SELF_PRINTED/B_READY 不实现 Focus/Seat/Foreground/Controller 四状态机，旧输入残留/reattach/replay 门仍未实现；不从可用 slot generation 推导 session epoch。 |
| W13 | detach/background/freeze 正交 | 目标 detach 不 EOF、后台输出留原 session、commit 后再 freeze、provider crash fail-closed。旧轮转/UART 策略缺这些目标，继续 TERM/FOCUS/SHELL 原任务，不给本轮局部修正加全量终端事务。 |
| W14 | 活动 guest 回收边界 | ws_destroy_impl:675 用 current_guest_ptr 拒绝当前 guest，并在回收前置 Dead；lifecycle destroy 拒绝 Running。当前 secondary 路径仍 boot ping/parking，未证明有并发运行 guest；不把旧单 hart 说明直接推断为现行跨 hart 可达回收缺陷。正式 stop/drain 另有原任务。 |
| W15 | 资源 slot generation 不复活 | release:355 checked_add，耗尽为0，slot_available 拒绝0；复用观察 slot2 generation1→2。该身份保护仅属于 resource gateway，不能代签 never-reused 正式 WorkspaceId、membership 或 focus。耗尽逻辑未在本轮运行至 wrap。 |
| W16 | destroy 与身份控制面分工 | 旧 destroy 只回收 guest 区域/页表/slot，不是 revoke/tombstone membership；D119 purge 前封存成员、User/Group 不被回收仍归正式生命周期。没有给 probe 创建补一个 Identity 表。 |
| W17 | 动态容量不由保留槽空缺决定 | **P2/已观察**：clean NORMAL 只注册0、1留空；ws_create:586 从0找 first-fit，选1后:594拒绝。返回 NoSpace 时原 allocator 仍空闲29360128B；B-present 控制返回2。立动态槽选择项目。 |
| W18 | GPA 总窗口与连续前缀分开 | context:128–133 明定 total=prefix+extra_n×2MiB；region_grow:274 返回连续记录长度。持续散帧控制为total6MiB/prefix2MiB/extra2，满足不变量，不将所有 scatter 路径一概判坏。 |
| W19 | 散帧后连续增长保持旧映射 | **P2/同源模型**：先2MiB+scatter1，释放邻区再grow1，原:768–775回复total4MiB/prefix4MiB/extra1；旧scatter GPA与新尾GPA都指向同一个HPA。立前缀完整性项目，最小方案不重排旧散帧。 |
| W20 | shrink/free/reuse 不留旧映射 | **同一提案/同源模型**：上述状态shrink1成功，total2MiB/prefix4MiB/extra0；:903按已错prefix unmap，真正旧scatter GPA仍映射到已free并reallocated的HPA。没有实际guest访问或TLB证明，不报已实现跨域利用。 |
| W21 | 资源归还按真实 allocator 行为 | region_free:209 明确忽略size，按start查整条in-use记录，destroy传total不能据此单独判前缀泄漏。本轮模型没有验证真正all-hart invalidation/硬件barrier，保持原MM审计边界。 |
| W22 | restart 返回新 id 而非保留原地址 | **说明债务/已观察**：低空洞下restart3成功返回2，HPA8e400000→8e200000；shared:205和HS头/693过度推广fixture同区保证。ws app确实查询new_id，因此只立说明对账，不加地址reservation。 |
| W23 | 验证计数与模型边界诚实 | 16唯一既有tests，8最终观察；first E0425链接0观察，原错误保留。原workspace/allocator全文嵌入并核SHA，其他依赖模型明确列出，不能报actual rlib/guest/真实page-table覆盖。 |
| W24 | 新提案不冒领普通执行 | 两个实现修正及一个说明修正独立、小范围、PROPOSED；登录、shell、普通`/app`/`/deps`与持久fork仍由既有C5切片。没有修改规范正文、OS源码或原任务状态，没有开启并行M1 apply。 |

## Findings and limits

观察器 fixture 在 allocator 的固定保留区模拟 A/B；区域分配与 slot/generation/dispatch/grow/shrink/restart 使用原代码。MMU adapter 只记录 `(root,GPA)->HPA`，hfence 为 no-op，frame accounting 为 no-op，lifecycle 建立必要上下文而不拷贝 guest 镜像。结论是原控制流与布局坐标的不一致；实际 PTE 内容、并发 hart、TLB、用户访问及隔离失效不在本轮实测范围。

三个提案不实施正式多 workspace 创建、认证、group、focus 或新分配器；原接口在 FINAL-1 删除时允许由可核查删除/替代证据关闭。restart 接口本身返回新 id，纠正注释比强行保留旧 HPA 更符合当前范围。其他 IDENTITY-2/FOCUS-1 缺口已有明确 task/spec，未重复立空壳 change。

## Validation and preservation

固定 absolute stable cargo/RUSTC/RUSTDOC 1.98.1，显式 aarch64-apple-darwin，两个既有 shared targets 共16项通过。observer 首次链接缺一个常量依赖，补齐后链接及8个独立子进程通过；各步输入SHA稳定。首次错误、最终源码及原输出均保留。只删除本轮 owned Cargo缓存与observer binary，原日志/快照保留，不清理他人缓存。

三项提案与 umbrella 分别执行 OpenSpec strict。出版仅加入本轮报告、提案、证据及 README/plan 的审计导航；34项 foreign tracked 内容反向对账，原OS实现与并行M1文件保持。只读 verifier 绑定输入/原日志/报告/提案与未实施状态，后续正式 apply 可使 `--current` 不再适用。

## 后续跟踪：restart 合同注释同步（2026-10-04）

`legacy-workspace-restart-contract-reconciliation` 已按[核对与验证记录](../../legacy-workspace-restart-contract-reconciliation/evidence.md)完成注释同步。shared/HS 注释现描述 occupied target 的 destroy 后通用 first-fit create、实际回复的新 id，以及目标销毁后 create 失败不回滚；同 id/同 HPA 被限定为固定 NORMAL fixture 观察。原 `restart-lower-hole` 观察仍为成功返回 id 2、HPA `0x8e400000` → `0x8e200000`。run.sh 既有 fixture 判定代码和值保持不变。该文档工作不实现正式 workspace/focus/identity/lifecycle，也不改变这些正式项目的实施状态。
