## 1. 初始栈绑定修正（已实施；guest 限制见 evidence）

- [x] 1.1 核对 Stack、pager/population、双 guard、selector 与共享 ordinary/boot final gate，保留普通 Anonymous/TLS 的合法角色。
- [x] 1.2 在原共享初始布局验证补齐 Stack kind、pager/population 与双 guard 的机械检查，不新增 truth、ABI 或兼容路径。
- [x] 1.3 将两个错误现状观察转换为拒绝回归，核对 StartFailed、Move/Delegate/pin/budget/reservation rollback；覆盖合法部分/全部commit普通栈与BootWired栈。
- [x] 1.4 执行适用启动/VM/pager与正式构建门，保全真实证据层级、清理专属Cargo缓存；不以host通过代签普通应用。
- [x] 1.5 完成 OpenSpec strict、引用及 diff 检查，回填原 LIFE-1 证据，不改变 C4出口或C5 apply。
