# BP3 最小交接的受限 Namespace wire（2026-10-20）

原 Namespace endpoint 新增 `REPORT_HANDOFF` Start：零 scalar、零 descriptor word、一个零权 Namespace Borrow；成功仅返回原 PM `Started` epoch。Kernel 按 operation 分别要求 Read bit 或 Report bit，并核对真实 System caller、原 Namespace binding、assembler provider、Borrow scope、deadline、reply 形状。PM 的普通 Start 仍转移同一 Namespace；仅原 assembler 为精确选中的 loader 且声明匹配的 target 生成 Read|Report grant，其他普通服务保持 Read grant。provider 从 Kernel `DescribeBinding` 取得 selector/revision/instance，调用原 `RuntimeAssemblyOwner::record_loader_handoff`，不接受请求自报身份或 epoch。

定向 Host 证据：共享 Namespace 9 项、ProcessService 11 项、Native handoff trap 1 项、system-services Namespace 7 项、Kernel prepared Invoke 1 项、机器 Namespace policy 1 项通过。`git diff --check` 通过。Kernel 的完整动态 Namespace 生命周期测试要求外部 M1 Source/manifest 工件，本片未运行；Guest 未验收。全仓 `cargo fmt --check` 在大量既存文件上失败，本片未做全仓格式改写。后续对抗复核发现首次提交的共享 policy 特例误把其他接口的 operation 4 限为 handoff 形状；修复后生成机器 profile 测试、Namespace policy 测试和跨接口 operation 4 回归测试均通过。packaging 的 assembler 原初始 slot 断言仍失败（实际 6、预期 5），该断言与本次 wire 无关，留作独立处理。

这只完成 transport 与原 owner 接受入口。当前生产机器仍没有选中 loader 的初始 Selection，候选 loader 缺少 scoped launch/status/stop/clock，故它仍不发送最小交接报告。重复报告被原 owner 拒绝；未知回复的状态查询和正式 loader 调用需要与后续 scoped 控制协议一同完成。交接不表示 Ready、TargetsReady 或持久 last-usable，BP3 与 M1 保持开放。
