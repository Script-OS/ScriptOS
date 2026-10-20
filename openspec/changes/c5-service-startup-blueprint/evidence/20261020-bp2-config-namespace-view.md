# BP2 已提交配置的 Namespace 只读路径：局部收据（2026-10-20）

输入为 `6b4dcf7b` 上的 Selection journal writer、F2 普通 SYSTEM launch 和原 assembler Namespace provider。配置 v2 对象上限 256 KiB，普通初始 Buffer 上限 64 KiB；本片复用原 Namespace Read 的 480 字节范围语义与 assembler 自有 RawStore client，不给 loader RawStore handle，也不增加 kernel opcode。

Selection terminal（或完整历史核验后的 NoChange）返回已核验的 next configuration ObjectId、完整对象长度和 payload offset。正式 Entry 只在原 writer 成功后把它关联到已提交的机器 loader target。`RuntimeAssemblyOwner` 在第一次普通 launch 时固定该 ObjectId、长度、payload offset 和 operation selector；临时 `RuntimeLaunch` 清理后仍保留本次绑定，第二次同 target launch 不会替换它。Namespace provider 取得 Kernel `DescribeBinding` 返回的 selector、assembly revision、package instance，三者全匹配才把配置的**payload slice**通过`/system/loader/configuration`暴露给该实例；普通 Package 路径继续原 checked view。错误 selector、revision、instance 不触及 RawStore。

每个非 EOF Read 将 view offset 加上已核验的 payload offset，再用 assembler 原 RawStore owner window 发起一次 `ReadObjectRange`；复制到独立 Namespace response page 前核对原调用终结、total 等于提交时完整对象长度、copied 等于 payload 剩余字节与请求长度的较小值。Raw 回复错误或非 canonical 结果使 provider fail-stop，不换 ID 重发。view offset 达到 payload 长度时返回 EOF；单次请求仍受共享 Namespace 合同的 480 字节上限。`operation_budget_ceiling=1` 是单次 Read 的 units ceiling，不是累计读取次数。

验证：双特性 Host `assembler_raw::assembly::tests` 13/13、selector 持久绑定 1/1、配置范围路由 1/1、Raw range 回复边界 2/2；`runtime-native::namespace::tests` 1/1；`openspec validate c5-service-startup-blueprint --strict` 有效。`nightly-2026-07-20` 离线对 `targets/scriptos-rv64.json` 的正式 `scriptos-assembler`、`c4-memory-import,package-verification,m1-boot` 编译型检查通过，使用的 profile 是只用于类型检查的临时占位文件，绝非可运行的签名机器工件。定向 Cargo 命令与目标构建不代签 Guest 运行、资源预算或实际启动。

机器 producer 仍提供空初始 Selection locator，当前 fixture 是 `native-content`，尚无真实常驻 loader ELF/签名 Package/Action、完整流式配置 consumer、启动上下文核对或 Guest Ready。管理 grant、last-usable、图启动/观察/停止仍开放；BP2/BP3 和 M1 均不能据此关闭。
