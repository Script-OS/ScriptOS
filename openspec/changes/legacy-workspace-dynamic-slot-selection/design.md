# 设计边界

先核对 NORMAL 的 register(0)、ws_self 对 clean mode 的门控以及 ws_switch(1) 的延迟 fixture 创建。固定保留 id 与实际占用是两个事实：动态分配器直接枚举 2..WS_MAX，不以保留槽是否占用推导动态资源耗尽。slot_available 继续执行 generation!=0 校验。

本轮 host 观察用原 ws_dispatch/ws_create 和原 alloc.rs，外部 lifecycle/映射/console 为模型。它证明错误分支选择，不能证明完整 guest 创建成功或正式创建授权闭环。验收须检查保留槽空缺/存在、B 销毁后、真正动态满槽及退役槽；真正 NoSpace 不得产生额外资源效果。

本项已在 `workspace.rs` 实施为动态 id 候选范围选择，并有对应的单元测试和 host lifecycle harness 证据。它不实现正式创建授权、FOCUS-1 或 IDENTITY-2；这些闭环仍由各自的架构任务处理。若 FINAL-1 后续删除此旧接口，应以明确的删除与替代证据关闭本项，不能留下仍可构建、调用的坏分支。
