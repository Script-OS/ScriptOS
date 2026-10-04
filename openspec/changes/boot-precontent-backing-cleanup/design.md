## Context

materializer journal 持有 resident/leaf token，adapter record 仅保存 transport correlation；HiveBase 仍拥有物理 backing。Acquire 的 receipt 移入 `ResidentPageAuthority::Materializing` 后，materializer 不再持有可传给 `abort_acquired_backing` 的原 receipt。内容未提交的失败因而经 `(ResidentPageId, backing_operation)` 的原 cleanup 接口关闭；不能重造 backing receipt，或把 journal 复制成第二 authority。

当前 `abort_prepublication` 为尚未发布的页先取得外部清理证据，再消费本地 leaf/VM reservation 和 resident token。`VmBoundMaterializing` 只持有未发布的 `PreparedPageMap`，没有 PTE V 或 resident attachment；不能把它混同已经公开的 VS mapping。已发布页仍必须先撤 PTE/fence/attachment，再走 `Scrub`。

## Decisions

1. 由 adapter 原 record 的 exact resident generation、acquire operation、identity 与 phase 决定已有 cleanup operation。`BackingLive` 使用 `AbortAcquire`，`ContentLive` 使用 `Scrub`；相应 terminal 只能重放原完成事实。未知、错代、cross-kind 或其它相位拒绝，不能降级为无操作成功。
2. 复用原 `release_page_classified` 的请求构建、身份核验、pending request 与 terminal tombstone。不得增加第二计数器、持久 cleanup journal、裸地址选择或重新 prepare backing。当前 `ScrubbedResidentReceipt` 消费者需要的是 exact page/backing 已清零关闭的证据；它只在既有 HS success 已认证后构造，禁止调用方自行补造。
3. 对任一选定 operation，显式 `Uncertain` 只重发同 operation id、逐字段相同 request，保留所有本地 token；authenticated rejection 不等于 cleanup 成功，fatal/correlation drift 保持 sticky quarantine。terminal 重放不再上 wire。修复不得通过把 `WrongState` 改成可重试状态掩盖错误选择。
4. 保持 materializer 的原逆序清理和 released counts/digest。验收必须证明首个尚未初始化 backing、后续 Acquire 拒绝、Initialize 拒绝、未发布 VM binding 三类路径均能关闭；已 content-live/已发布页的 Scrub、fence/attachment 顺序继续成立。

## Validation

验收范围同时包括 transport building tail：backing receipt 已消费后、VM bind或Initialize拒绝时，原 tail token 仍需经同一 phase-aware cleanup关闭；receipt尚未移入resident的 rejected-backing abort路径不能代签此边。内容已经成功的transport页仍按原PTE/fence→Scrub/recycle顺序清理。此补充只扩展同一错误选择的consumer覆盖，未实施修复。

先把本次仅存在隔离副本的观察断言改为正确行为回归，经实际 `BootResidentGateway::scrub_backing` 入口检查 wire operation/id 和 exact typed completion；较低层 helper 测试不能作为替代。联合 seam 再证明失败页及前序页逆序关闭、resident generation 推进、lifecycle/VM reservations 归还、实际计数不因第二页 pending 丢失、唯一 transaction/source borrow 保留至 rollback receipt。

运行原 gateway、预算、lifecycle/resident/VM 定向回归，记录实际匹配数量、完整日志、source SHA 与 owned Cargo target 清理。只在原可达 test generation 支持同因故障注入时补 guest 证据，不新增生产 runtime flag/测试 authority。严格 OpenSpec 和限定 diff 通过后按原 apply 门处理，不以提案批准替代 C5 durable Audit 决策。

实施仅在原 `BootResidentGatewayAdapter::scrub_backing` 根据 exact correlation record 的 phase 选定 `AbortAcquire` 或 `Scrub`，随后沿原 `release_page_classified` 重验 generation、backing operation、身份与相位。pending uncertain 保持同一选定 operation/id；成功后依原路径生成 cleanup receipt。materializer 的 journaled 调用及其逆序回收不改，测试 fixture 只注入首个内容初始化失败以检查该 seam。结果见[实施记录](evidence/results.md)。
