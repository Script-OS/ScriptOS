## Context

MM 的 `prepare_degraded_bulk_buffer_window_reservation` 查同 requester/request 的 Projecting/Reserved，后续仅由 high-water、额度和槽位控制新请求。它没有以 profile 查首次发布。kernel `publish_bulk_buffer_window_inner` 用 `bulk_buffer_for_request` 恢复原对象；该查询也不约束其它 request 使用同一 profile。fresh 分支重新计算 deadline 并发布新 Buffer/source grant。

额度不足会拒绝第二次选址，但额度不是 profile 的实例数约束。MM 观察用原合法输入与另一合法输入分别核实两者；没有改变生产预算。kernel 观察保留原 sealed policy、owner mapping、Endpoint/provider route 与 ready 状态，只给第二个请求选了另一个合法 reservation/GVA。

## Decisions

1. 保持现行 profile、request、reservation 与 Buffer 分型；首次成功把既有 generation 内的 owner/profile 固定到原 request 和发布事实。原 request 同字段恢复，另一 request 结构化拒绝，不能假借“重放”刷新 grant。
2. MM 必须在新增 placement/usage 前拒绝；kernel 必须独立在任何新增 Buffer、mapping、source handle effect 前拒绝。MM 的私有布局不是 kernel authority，不能以只修 MM 代替唯一正式发布门。
3. 复用原 generation、profile journal、Buffer 和 MM runtime 事实。先核定 Close/terminal/最终回收后的事实寿命与 exact teardown；如原事实不足，扩展其有界消费状态，禁止另造平行策略表或把 live lookup 的空结果当作首次发布证明。保留原事务一次发布和失败原子性。
4. 不缩小额度、不修改 policy/ABI revision、不增加可配置 instance-limit。DMA、匿名请求序号与普通 custody/recovery 的独立债务不混入本数值有限、身份明确的发布约束。

## Validation

将错误现状观察替换为主模块回归：首次成功、等值 lost-success 返回原对象/handle/grant；更高 request id 的同 profile 请求拒绝且全部状态不变；不同合法 profile 仍独立成功。覆盖源句柄缺失/重复/过期、source Close、terminal/回收、额度或 handle 满、字段漂移与失败后原 key 重试。不能靠第二次请求恰好额度不足来验收唯一性。

运行限定 MM 模块、原 MemoryControl device release host 闭环和 bulk/DMA production-shape fixtures，再完成适用的正式构建/栈/容量检查。主机夹具中的 Resident/HS 测试 gateway 与 CustodyLatent view 不证明实际 guest PTE、硬件 DMA 或十一根端到端；C5 登录/shell 与 `/app`/`/deps`仍由原任务持有。
