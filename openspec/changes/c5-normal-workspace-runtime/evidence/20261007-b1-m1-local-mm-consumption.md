# B1 M1 local MM 消费接线

开始固定Git `1de092ebfb05d1a4d4e90c2e79dbda85b0323554`，exact push/remote及review已验收原2.3.2.1。原2.3.2.2先记录范围，产品尚未编辑；2.3.2总项及2.2/2.3/2.5继续开放。

原shared合同是SYSTEM roles `[1,2,3,4,5,6,7,8,11]` 与NORMAL `[1,2,3,11]`。NORMAL Assembler为local index3/role11，index2是Audit/role3。原MM endpoint/operations仍按旧C3/C4 index：NORMAL3被解释为Block，允许op1/3、拒合法content op4..8；SYSTEM8按Identity只允许bulk4、拒原NativeHeap ReserveAnonymous5。endpoint slot4在Block/Identity/Assembler同值，不能据此推role已绑定。Device/DMA实际grant、profile、custody仍有后续门，这些旧shape admission条件反例不是授权bypass或guest结果；SYSTEM8旧bulk4允许，原bulk profile来自actualMM blueprint/owner/custody，不能报告profile必错。

本片用已验收的原ledger retained source/role投影选择同一MM row的role/endpoint/operations。MM provider为local index1/role2，在两合同同值；要核同源provider存在及实际role，不按request/count猜测，也不把role裸值当local index。SYSTEM Block/RNG的DMA key需以同一批准role关联原bundle local index，保持原active MM/profile/resident/budget来源。

传递范围包括原 `formal_ordinary_invoke_client_handle` 的MM分支、provider反查和Start；InvocationRequest/Received/received identity末尾endpoint eligibility；Wait/Take/Cancel/Close；PreparedFormalOrdinaryInvocationObservation provider snapshot；Start、provider Receive、Reply、普通/Entropy组合Wait的preflight/revalidation；MM bulk/pinned proof与Reply提交前复验。原observation已经保存caller_start.context.subject，重取原ledger/StartFact/receipt即可，不另存role/selector/roster owner。anonymous内存与backing仍由原ActiveMemoryControl、committed pages与HS journal负责，本片不修改其grammar或资源owner。

原C4 Raw/Package服务索引路由留原2.3.2后续子片，MM index1分支可独立闭合。不能把只增加Start表作为完成；所有MM相关源投影与复验必须同源。原完整StartFact/receipt、Active/终止、对端Ready、deadline、当前HandleTable、grant、budget、custody及2.5门保留，允许Unhealthy读取身份不等于允许ordinary operation。

旧host transport/shape controls中有任意role或User身份配合trusted root index的分层fixture，它们不代表native BootRoot已认证或完整published lifecycle。新增控制与验收需分别声明source合同fixture、原transport owner实际执行、native编译及未完成的两kernel/guest范围，不由纯数据测试冒称实际启动。
