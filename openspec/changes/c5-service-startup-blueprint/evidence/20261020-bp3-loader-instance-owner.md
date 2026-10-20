# BP3 assembler 保留所选 loader 的精确启动事实（2026-10-20）

原 `RuntimeAssemblyOwner` 在已提交 Selection 对应的 loader launch operation 上保存 `(ProcessHandle, lifecycle_epoch)`。写入发生在 PM 原 Invocation 的 typed `Started` 回执、Invocation Close、原 child LaunchAuthority Close 及 `RuntimeLaunch` 退役之后；错误 operation、重复绑定、错误 handle kind、非 Started 回执和未退役 launch 均拒绝。ProcessHandle 来自同一次 `StartPrepare` 保存在 `StartedOrdinary` 中，epoch 来自同一 StartPermit 的 PM Commit 回执。该值只是历史启动事实；读取者仍须向原生命周期 owner 验证当前实例，不能把它当作 Live 或业务 Ready。

`cargo test -p scriptos-system-services --lib`：373 通过，覆盖退役前拒绝、错 operation、失败回执、无效 handle 和重复绑定。使用生产相同的 nightly 2026-07-20、自定义 RV64 target、SYSTEM assembler linker 与既有 root profile 构建 `scriptos-assembler`：编译及链接通过。该 profile 来自此前冻结产物，仅用于本次编译检查；没有重新运行机器 producer、Stack/SP proof 或 Guest。

当前机器初始 Selection 仍为空，故生产分支尚未执行此绑定。loader 仍未取得 assembler 控制入口；此片不完成 scoped launch/status/stop、`BoundToLauncher` 或 BP3 验收。
