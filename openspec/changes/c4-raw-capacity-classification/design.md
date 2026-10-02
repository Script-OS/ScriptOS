## Context

`RawStoreAnchor::validate` 经 `validate_capacity_facts` 接受 `allocation_cursor == committed_capacity_bytes`，raw-store v1.1 §1 也明确该值表示没有下一页。`raw_store_allocate_data_page` 对无法分配的 cursor 返回 `InvalidAllocationCursor`。但 `raw_store_place_object_record` 入口把非法 `page_count` 和 `!valid_data_page_offset(cursor, capacity)` 合并为 `InvalidObjectPayload`；capacity sentinel 因没有完整下一页而不满足 `valid_data_page_offset`。

Native ObjectPut 调用链 `prepare_new_object_put_layouts` 已将 Receipt、record、Object COW、Ref COW 中的 `InvalidAllocationCursor` 转为 `RawStoreProviderStatus::ResourceExhausted`。`commit_object_put_new` 再把该 provider 错误恢复为原 mounted owner并保留 ticket；同一调用链的其它预 I/O layout错误成为 Integrity/Fatal。故共享 core 的错误分类会直接选择普通可重试失败或完整性 fail-stop。

## Goals / Non-Goals

**Goals:** 合法 payload 在 committed capacity 无剩余目标页时返回既有普通容量耗尽错误；损坏、非法 payload 和越界/错位 cursor 仍 fail-closed。

**Non-Goals:** 不增加容量、不改变 record/COW 布局、不更改 wire status、不调整对象字节上限或 history/staging/MM capacity；不加入第二套 caller-side预检查。

## Decisions

1. 仅当 `page_count` 合法且 `cursor == committed_capacity_bytes`（规范允许的 exhausted-end sentinel）时，`raw_store_place_object_record` 返回 `InvalidAllocationCursor`。非法 `page_count` 仍为 `InvalidObjectPayload`；错位、低于 arena、segment-header、超过 capacity 等其他无效 cursor 仍为 `InvalidObjectPayload`，既有完整性拒绝不变。跨 segment 与完整 record placement 规则保持原样。
2. 用原 raw-store allocator/layout 核心构造容量正反对照：相同有效 zero-byte intent、verified payload 与 ledger closure，容量恰好能放下完整 record 时布局成功；仅耗尽目标 committed page 时得到 `InvalidAllocationCursor`，不是 `InvalidObjectPayload`。测试不得复制 guard 或只测试错误映射 helper。
3. 保持 Native caller 对 `InvalidAllocationCursor` 的 `ResourceExhausted` 映射和其它错误的 Integrity/Fatal 分流不变；定向测试或静态核对证明修复抵达该既有普通错误路径。
4. 不更新 raw-store v1.1 或 Package 格式规范：其既有语义已经规定 capacity sentinel 与容量耗尽行为；本 change 修正实现分类与测试。

## Validation

- 定向运行 raw-store-format 下容量边界正反对照及非法 cursor 对照，并记录 exact test filter 与 RC。
- 静态核对 Native raw-store caller 对 `InvalidAllocationCursor` 的 `ResourceExhausted` 分流及其他错误的 Integrity/Fatal 分流；除非另有真实 Native runtime 记录，不将静态链表述为 runtime 验收。
- 运行 `openspec validate c4-raw-capacity-classification --strict --no-interactive` 和改动文档链接检查；不以 host 检查冒充签名盘或 QEMU runtime 验收。

## Risks / Trade-offs

错误分类修复会让原本被 fail-stop 的容量边界回到 retryable provider path。必须确保只对“无可分配 page”使用该分类，不能把坏 page count、损坏的 segment inventory 或非法物理占用合并进普通容量错误。
