## Context

`prepare_degraded_device_layout_reservation`、bulk admission 和匿名 admission 按 requester/request 查原记录，再按原 layout high-water 判断新请求。`driver_dma_window_target(&self, caller)`只验证身份；`handle_acquire_pinned_dma_window(&SystemMmBootRegistry, ...)`构造op5 descriptor并转发，成功和失败均没有本地请求状态提交点。

kernel op5 的 `MmDmaPinPlan`、原pin receipt及唯一source handle约束同profile恢复。它不持有MM的其它operation/request历史，不能替代本地跨操作受理规则。正式driver使用两个连续请求号说明现有正常路径遵循该规则，但不能代替provider拒绝错误输入。

## Decisions

1. 先固定原generation/Process完整幂等key与Pinned DMA operation/profile字段，再调用op5；新key须高于原MM高水位，已有key只能等值恢复。保留device Release沿原创建key的生命周期，不将各操作强行合成一个资源对象。
2. 在原root/profile的有界事实内保存受理、未决和已发布状态。只有明确effect-free失败才按既有受理契约终结或开放原key重试；回复丢失、超时或结果不明保留同key，不能让更高请求越过尚未判定的请求。设计必须说明容量、终态清理及高水位寿命。
3. 恢复依然调用原kernel publication事务取得首次对象/source handle/grant，不能自造返回grant或以MM本地事实替代pin authority。source Close、过期、重复或kernel terminal只恢复原终态，不重新签发。
4. 不新增全局请求表、parallel policy resolver、virtual placement或第二份resident/Preserve charge。bulk的单次profile消费、匿名退休/退款、ordinary D90及动态DMA另行推进。

## Validation

原module回归须覆盖：device之后同号/更低DMA请求零op5调用；新DMA成功后高水位推进；随后device/bulk/anonymous复用该key拒绝；等值lost-success恢复原对象/handle/grant；换profile或字段拒绝；ambiguous恢复、有限容量和终态清理。不同caller的序号不得互相退休，device Release仍可恢复原生命周期。

当前观察只执行MM authorization/decoder/target，没有动态调用Native adapter。新修正必须加入受理到publication的适用组合验证，不能把“MM解析到target”当作DMA成功。原三根host gateway与正式C4十一根/硬件效果分层；本项不开放C5 apply。
