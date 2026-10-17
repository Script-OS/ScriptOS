# 2026-10-18：system-services 单 C4 测试 cfg

基底 `f508d9542e7a8554031aca9cfb4cf36fd063f01c`，独立关闭 `ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01`。本片只修测试配置，不推进 handoff 第7/8项或 M1 验收。

## 原因与修复

`assembler_ordinary` 公共模块要求 c4-memory-import 与 package-verification；原 assembly_runtime 的测试 include 仅要求 c4，合法单 C4 组合因六处不存在的模块引用而编译失败。现在把这一处 include 改为相同的双 feature 条件。它位于原 `#[cfg(test)] mod tests` 内，生产代码、Cargo feature传播、依赖、ABI、Native fixtures、测试体、容量与所有原ignored均未改。

include仅控制 `ordinary_consumer_recovers_only_known_idle_frames_and_keeps_unknown_move_custody` 一项，原18种模式仍在双feature完整执行。单C4与双feature的23项差集为该case、assembler_ordinary模块2项及原mm_registry ordinary模块20项；后两组本来就受package-verification约束。不能把双feature当成单C4的成功证据。Luna独立核对名单和模块条件，与Root结果一致。

原Native21 `services-c4-v3` 六处E0433失败保留。其request的689份有效公开输入与本片before逐字相同（去掉3份已删旧adapter记录的null项），足以复现本片基底反例。

## 同源执行

689公开输入，只有assembly_runtime.rs的单个cfg hunk改变，688份未变。source-final-v1.json SHA256 `1b0d0a8dcc6081f04767b4956c63d089cd545670a150c87b47f0d24c8ba0216b`；patch SHA256 `831daf31bf77fb1a0c3c287ec7145683a55b374719a43d54890b58b2c2db09ce`。证据根 `target/evidence/m1-20261018/system-services-c4-test-cfg-v1/`；final-source-join-v1.json SHA256 `097f73ddfaae518a15dd27f24095c6ecd393febc49c32ed8aad12cb31c20582f`。

| 完整lib配置 | pass / failed / ignored / filtered | receipt SHA256 |
| --- | --- | --- |
| `default-v1` | 332 / 0 / 0 / 0 | `e926de28b4f343a1c3e77cbb7e1b835a350c463effde1a901ed05e0a3a134794` |
| `c4-v1` | 433 / 0 / 0 / 0 | `72cae36c5e39999086911eb3cfdd440e734ae4744e0ecf21a4cd804c35373686` |
| `dual-v1` | 456 / 0 / 0 / 0 | `a18f93734e90f65e8439a34880652a1699fb36a7ec8a2a0f56c99c3cf0bdec50` |

三组均stable/offline/locked、jobs2/incremental0、原32MiB测试栈，无过滤。默认332与原默认名单完全一致，正式双feature456与原双feature名单完全一致；新可执行的单C4为433。未写镜像式测试，直接用这三个真实编译/运行组合验证配置边界。没有生产行为变化，不重跑无关Kernel/emitted/Guest资源门，也不继承这些门的完成结论。

最终结束后核3个actual libtest工件，双次lsof无打开文件，仅移除本轮owned `target/m1-f2-host`，保278项依赖/指纹和全部日志。allocated毛移除197066752B，非保留证据后的净增量；cleanup receipt SHA256 `c8a2dd3f2dfe6ab7712f00a321cdcbd79ade2bf59e156223cd1a627ea8e1146f`。未读取/hash私钥、opaque Source、raw disk或private handoff。
