# StartCommit 初始栈 typed binding 完整性

## Why

[Native ABI §4.3](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)要求 `stack_mapping_id` 指向 exact Stack MappingRecord；[启动架构](../../../docs/architecture/execution/startup-and-exit.md)区分普通 ServicePager 的 DownwardStack 与 BootWired 的带双 guard、FullyMapped 栈。当前 `validate_layout_snapshot` 对 selector 只核 generation、RW+NX、SP 范围/对齐与所声明的 guard，没有核对所选 record 的 Stack kind 或 pager/population 组合。

隔离 host fixture 已确认两个现状：原未修改的 Anonymous/FullyMapped TLS record、双 guard=0，被 descriptor 选作 stack 后成功 Prepare/Commit 并 ProcessLive；保留正确 Stack kind/权限/guard，但把 ServicePager population 改成 FullyMapped 并正常重算 seal digest，也成功 ProcessLive。第一项不依赖伪造 digest、PTE 或私有 slot 腐化。

## What Changes

立项在现有共享初始执行布局验证中要求 exact Stack kind、正确 pager/population 和永久双 guard，再核 SP/真实 PTE。复用 MappingRecord、InitialPagerMode 与原状态机，不增加第二份 stack 真值或能力。

本 change 已按共享 final gate 实施，并以真实 host VM/HandleTable fixture、BootWired 路径及 RV64 正式构建验证；执行证据见 [evidence](evidence.md)。普通生产 User/assembler 输入还未完成，本轮不宣称公开用户可达越权或完整 guest 启动验收。

## Capabilities

`skip_specs: true`；现有 Stack/启动契约的机械修正，不新增 ABI、StackHandle、receipt、预算或兼容例外。

## Impact

修改 `lifecycle.rs` 共享 layout validation 与定向测试，核对 ordinary Prepare/Commit 和 boot draft 调用影响。保留通用 Anonymous 数据 mapping 的合法性，不能把所有 RW+NX record 都改成 Stack；合法 fully committed 普通栈仍用 DownwardStack/committed_size=size 表达。原始缺口与纯测试观察见[逐项审计](../poc-to-target-cutover/reviews/20261003-start-transaction.md)。请求 deadline 与文档冲突由其它独立 change 持有。
