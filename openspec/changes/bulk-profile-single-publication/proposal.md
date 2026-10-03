# Bulk profile 的单次发布约束

## Why

Memory Service 的 SystemMemory 契约要求一个 bulk profile 只铸造一个 Buffer。当前 MM 只按 requester/request 恢复 layout，kernel op6 只按 generation/owner/request 查 Buffer。更高 request id 可以绕开原发布事实，再为同一 profile 建立 provider layout、Buffer 与新的 absolute grant deadline。

MM host 观察在原 4 页输入下被额度拒绝；合法的 7 页测试输入经原 parser/stage 接受后，出现两条同 profile 的布局。独立 kernel production-shape host 夹具接受第二次发布，两个 Buffer 使用相同 owner mapping，deadline 分别为 1150 和 1155。两夹具没有组合成实际 MM binary/十一根 C4 Endpoint 运行，不宣称普通用户可达、跨域映射或实际设备效果。

## What Changes

立项在原 MM admission 与 kernel bulk publication 事务内落实 generation/owner/profile 的单次发布约束。原 request 的等值恢复保留唯一 Buffer、provider reservation、source handle/grant；换 request id 不得重新发布同一 profile。拒绝须发生在新增选址、计费、Buffer/handle 或 mapping effect 前。

状态 **PROPOSED，未实施**。证据见 [普通 SYSTEM MM 请求逐项审计](../poc-to-target-cutover/reviews/20261003-mm-system-runtime.md)。15 项既有 host tests 通过，两项错误现状观察另计；所有零选、编译错误、额度拒绝与修正记录保留。

## Capabilities

`skip_specs: true`：落实已有单次发布契约，不新增 capability、wire revision、instance-limit 或兼容入口。不能把现行代码的“每 request 一个”反写成新的目标规范。

## Impact

拟限于 `mm_registry` 的 bulk admission、原 MemoryControl/Buffer publication 事实与相关回归。单次消费事实由既有 generation 生命周期保存；设计须说明 source Close、Buffer terminal/回收后为何不能重新发布，不能仅扫描 live 对象后默认可重签，也不能引入平行 policy resolver/registry。

DMA、匿名 commitment、generic custody、D90/D130 和请求序号命名域的其它问题独立处理。生产额度、C4 工件、权威规范正文及 C5 apply 不由本提案改变。
